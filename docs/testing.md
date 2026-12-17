# Testing policy

## 2026-12-05 · 第一版 Agent 工作区 UI 主线纠偏（Windows/macOS CI通过，桌面待验）

- 按用户反馈暂停后端终局扩展，第一版聚焦本机项目/会话工作区：真实 CLI 会话为中心，默认任务上下文侧栏，项目文件与任务面板互斥；统一项目栏、标签、面板间距和 Slate/单一运行强调色。
- 首屏 UI 收敛切片：宽屏启动台改为顶部对齐、受控 720px 内容宽度并收紧纵向间距；任务右栏保持 420px 与现有 overlay/单列断点，仅压缩标题、说明、卡片和错误提示间距。
- 浏览器缺少 Tauri bridge 时，任务读取错误增加纯展示标记并使用紧凑中性提示；仍保留 `role=alert`、错误详情、重读入口和操作阻断，真实后端错误仍保持普通醒目错误态。未改变 IPC、后端状态机或 CLI 权限。
- 新增 2 条 DOM 回归：bridge 缺失不冒充任务成功，真实后端错误仍可见且可重试；受影响的 `App.dom.test.tsx` 15 条通过。
- 本轮本地 `pnpm check` 14/14 通过：前端 27 文件 270 passed，Rust/TUI/build 通过。共享 Playwright 预览确认 2560×1215 下启动台内容从 y=155 开始、宽度 720px，任务右栏仍为 420px；浏览器仍因缺少 Tauri `invoke` 显示诊断错误，未将其当作桌面验收。
- 提交 `e47b235` 的 GitHub Actions run `47465332576` attempt 2 已通过：Windows 与 macOS 两个 job 均成功；首次 attempt 的 macOS 既有 `AcpComposer` 用例出现一次性失败，重跑后通过。
- 真实 Tauri 源码版通过临时 identifier `com.sophiadata.agentterm.dev` 启动，窗口路径为 `src-tauri/target/debug/agentterm.exe`。1100×720 窗口截图确认项目/会话左栏、中间启动台/CLI 主舞台、默认任务上下文右栏均可见，右栏约 420px，启动台 CTA 和任务刷新/重读入口可达。旧安装版未关闭，源码开发进程已停止。
- 720×520 最小窗口截图受 Windows 窗口层级/屏幕采集干扰，未取得可信画面；未将其记为通过。
- 通过 Windows UI Automation 在源码版窗口完成一条真实主路径：已登记 `AgentTerm` 项目 → 选择 Claude Code → 打开真实 Claude CLI 会话 → 窗口出现会话标签、终端区、运行中状态和任务关联区 → 行内确认结束 → 标签变为“已结束 · 已停止”，测试会话对应 CLI 进程退出。未发送业务提示词，未验真实输入/审批/输出内容；文件面板互斥、最小窗口和完整任务创建仍未验。第一版 UI 尚未完成，不宣称可发布。

## 2026-12-04 · 并行开发与中断保存规则

- 本轮仅修订开发文档；检查结果与后续 CI 见 [任务交接记录](handoffs/parallel-checkpoints.md)。历史代码测试、安装包与实机验收结论不据此升级。
- 前一阶段规则候选提交 `5a3718790e4c0edc480ebf9528dd5d5bf8dd6d68` 的 [GitHub Actions 47285942900](https://github.com/SophiaData/AgentTerm/actions/runs/47285942900) 三个 job 均成功，Linux/macOS/Windows 完整 `pnpm check` 通过；该阶段本地仅做文档格式、结构与 15 项契约检查。后续基础文档和导航有实质变更，必须核对 [PR #127](https://github.com/SophiaData/AgentTerm/pull/127) 当前候选及合并后主线的检查，旧结果不覆盖新变更。
- 阶段性 WIP 提交允许检查未完成或失败，必须如实记录；交付/合并仍以候选提交的完整 `pnpm check` 为准。当前普通任务分支推送不触发质量门，通过草稿 PR 获取 GitHub Actions 验证。
- 主会话顺序自审，无子代理或独立 cc PASS；合并状态以关联 PR 为准，未宣称其他活跃会话已经读取执行。

## 2026-12-04 · 分发工作台持久队列身份 CAS 切片（未执行）

- 队首 promotion 现在必须携带并在同一账本锁内匹配完整队列身份 `(task_id, project_id, request_id, summary)`；旧 revision、队首身份错配和并发竞争不能越过 FIFO，拒绝路径不追加账本记录。

- 修正账本状态机：空闲队列变更不得漂移 `generation`；`RecoveryRequired` 期间允许安全队列变更，避免写入下一次读取即损坏的记录；普通 `claim` 不能越过已有队列，active 任务不能在锁外竞态下重复入队。
- 已补 Rust 回归断言：四字段身份错配保持队列/active/文件字节不变、空闲 generation 漂移 fail-closed、RecoveryRequired 队列变更后账本仍可读、已有队列阻断新 claim、active 重复入队保持账本不变。尚未运行这些用例、`pnpm check` 或 GitHub Actions，不能宣称编译或测试通过。
- 已补 promotion 文档 gate 回归：缺失文档、task_id/generation 错配和 journal 损坏均拒绝 promotion，并断言账本队列/active/revision/原始字节保持不变；匹配文档才允许绑定新 generation。尚未运行这些用例、`pnpm check` 或 GitHub Actions，不能宣称编译或测试通过。
- 已补前端 QueueList 回归：同 `taskId` 不同 `requestId` 的取消状态隔离、取消失败清理、未知状态按钮禁用；React key 和 pending 状态均按请求身份区分。尚未运行组件测试或 `pnpm check`。
- queued 请求现可独立保存 `requestSourceSessionId`：旧 4-token 队列记录读取为来源未知，首次写入迁移到新格式；来源 session 只作审计元数据，不复用 active owner 或执行 `sessionLink`。新增显式 `attach_queued_task_plan` 命令，在队首 revision/FIFO 锁内补建匹配计划；只有补建计划后才允许显式 promotion，仍不会启动 CLI。尚未运行迁移/命令回归。
- 工作台现提供队首“补全计划并预留”显式入口：提交 `PlanInput` 后只执行计划 gate 与 `Reserved` promotion，不启动 CLI；队列释放后的自动 promotion 仍未启用。已有文档不会覆盖，重复相同计划可幂等读取；队首被消费后前端会清理“正在预留”状态；同 ledger revision/generation 下队列身份不一致的迟到快照会被拒绝。
- `release_completed` 现在在账本 CAS 锁内重新读取任务文档，核对计划、证据、产物摘要和进程退出状态，再释放 active；文档/证据在核验后变化时不会释放；新增 callback 失败保持 active 的账本回归。尚未运行释放竞态回归。
- 前端快照接收会拒绝同 ledger revision/generation、同文档 revision 下缺失或身份不同的旧队列数据；旧后端省略 queue 时不会覆盖已读取的新队列。尚未运行组件回归。
- “补全计划并预留”采用两阶段失败关闭：先在队首 CAS 下幂等保存计划，再用最新账本 revision promotion；文档已保存但 promotion 未知时，队列仍保留，重读同一计划即可核实，不自动重建或重复派发。已补前端 IPC 回归断言：传递当前 revision/计划且不调用 `dispatch_controlled_task`；尚未执行该回归。
- 尚未验证来源 session 的真实 Tauri IPC、该入口的真实桌面 IPC、未知结果恢复、真实 CLI 派发/停止/超时/恢复，以及 Windows/macOS 无残留进程验收。

## 2026-12-03 · 会话项目授权与 Agy 配置写入安全修复（GitHub 验证待执行）

- 修复 `start_session` 后端未校验项目登记的问题：启动前重新规范化并核对 `ProjectStore`，授权锁覆盖后续 MCP/PTY 启动副作用，未登记、已移除或路径变化的项目在 MCP token、Agy 配置和 PTY 启动前失败；已授权的 canonical 路径直接传入启动流程，文件浏览复用同一登记路径校验。
- 修复 Agy MCP 配置写入的固定临时文件竞态：拒绝目标及全部祖先路径中的链接与 Windows reparse point，使用随机同目录 `create_new` 临时文件、写入同步；Windows 已存在目标使用 `ReplaceFileW` 尽量保留目标 ACL，首次创建才使用 `MoveFileExW`；保留原配置失败关闭。
- 新增登记路径生命周期、固定 `.agentterm.tmp` 不被覆盖、Unix 符号链接目标拒绝回归。曾误在本地运行 Rust 单测与 Windows 目标编译，但**不作为本轮验收证据**；按用户要求由 GitHub Actions `quality.yml` 的 macOS/Windows 工作流验证，Ubuntu 不纳入本阶段门禁。
- 未执行真实桌面 GUI、安装包、跨进程竞态、Windows junction/reparse 与生产配置验收；CI 通过也不能替代这些验收。

## 2026-12-03 · rc20 会话结束竞态补修与验收准备

- 主代理复核发现真实 P1：显式 stop 与 PTY watcher 没有统一最终化所有权，stop 可能先移除 live session，导致 reader 尾输出、finished 快照和用户停止原因丢失；同时历史 `output_bytes` 取可裁剪 scrollback 长度而非累计字节。
- 修复限定在 `src-tauri/src/sessions.rs` 与 `src-tauri/src/session_history.rs`：stop 先登记显式原因，由 watcher 统一等待读取收尾、封存 finished 快照并只写一次 End；历史字节统一使用 `OutputBuffer.end_offset`；重复 End 先校验载荷再按 first-wins 忽略。
- 新增回归：累计输出超过 scrollback 上限仍保留总字节计数；带有效摘要但非法字段的重复 End fail-closed。定向 Rust 回归通过：sessions 48 passed / 1 ignored，session history 17 passed；新增两条均通过。
- 完整 `pnpm check`：14/14 项通过，Vitest 27 文件 260 passed，Rust `agentterm_lib` 257 passed（4 ignored），TUI 18 passed；本轮尚未重新生成 rc20 安装包，也未完成 Windows/macOS 实机 GUI 验收。
- 已知残余：历史 End 写入失败仍只记录错误并继续，尚无持久 outbox；列为下一轮持久化可靠性债务，不以本轮通过替代。

## 2026-12-03 · Claude 风格 ACP 对话界面改版与 `v0.2.0-rc.20` 发布准备

- 在基于 `origin/main`（`5c40bef`）的 `feat/claude-acp-ui` 分支完成 ACP 对话界面改版（`src/acp/AcpRichText.tsx`、`src/acp/AcpComposer.tsx`、`src/acp/AcpSessionView.tsx`、`src/acp/AcpSessionView.test.tsx`、`src/styles.css`），同步将版本升至 `0.2.0-rc.20` 并更新 `CHANGELOG.md` 与 `docs/tasks.md`。
- 完整保留 `origin/main` 既有代码块原文复制、图片读取隔离、停止确认与折叠预览约束，新增 GFM 表格与列对齐、安全外链（含括号 URL）、复选框、分割线、删除线、斜体、多行引用、工具分类徽标/参数摘要、紧凑状态栏与轮次计时器、输入框自动高度调节及 `Alt+Y`/`Alt+N` 审批快捷键。
- 本地运行 `pnpm format && pnpm check` 全量 14/14 项通过：模板契约 15/15、Prettier/ESLint/TypeScript/发行版版本校验全绿、Vitest 27 文件 260 passed、Rust `agentterm_lib` 255 passed（4 ignored）与 `agentterm-tui` 18 passed、Vite 59 模块与 release TUI 构建通过。未在真实桌面 GUI 直接人工点按，待合并 `main` 后触发 GitHub Actions 双端构建与实机验收。

## 2026-12-02 · 取消 Agy 额度展示功能与 `v0.2.0-rc.19` 发布准备

- 按用户明确指令，在 `fix/remove-agy-quota` 分支通过 `git revert -m 1 36a2bae` 完整回退 PR #120（移除顶栏 `workspace-quota-chip` 展示、`useAgyQuota` 轮询 Hook、`types.ts` 限额格式化函数、Rust 后端 `tools::get_agy_quota` 接口及相关前后端单测，共 8 个文件 `+2 / -706`）。
- 同步将版本升至 `0.2.0-rc.19` 并更新 `CHANGELOG.md`、`docs/tasks.md`；在 `fix/remove-agy-quota`（产品提交 `6fed56e`）上本地运行 `$env:RUST_TEST_THREADS='1'; pnpm check` 全量 14 项通过：模板契约 15/15、Vitest 27 文件 259 passed、Rust `agentterm` 255 passed（4 ignored）与 `agentterm-tui` 18 passed、Prettier/ESLint/TypeScript/Clippy/Build 全绿。待 GitHub 三端 CI 通过后合入 `main`、触发打包并发布 `v0.2.0-rc.19` Pre-release，同时同步移除 `feat/teambition-delivery` 分支的额度展示代码。

## 2026-11-29 · DSH 第三轮 Windows 专项验收与窗口配置补修

- 初始产品28d7a6d通过三端CI46258442546，Windows构建46261177353的两份artifact摘要匹配。
  原生文件选择上传图片，ACP合成接收端SHA256与源文件一致；系统图片剪贴板经Ctrl+V预览/Enter发送到达。
  后续截图发现缩略图为破图，不能以存在Image节点算视觉通过；原生拖放未进入HTML附件处理。
- 最小修复src-tauri/tauri.conf.json：dragDropEnabled=false，依据已安装Tauri schema对Windows HTML拖放的要求；
  CSP保留default-src与style-src，仅新增img-src 'self' data:。产品e344986三端CI46262420244、Windows构建46262418070均通过。
  两份新artifact摘要匹配GitHub，复验使用此提交的便携版，不混用初始包的运行结论。
- 新包图片缩略图截图正常；受控Windows Forms OLE拖入图片并发送，接收端SHA与源文件一致；原生Ctrl+V也送达一张图片。
  拖拽探针初期未启动鼠标按下/受隐藏窗口影响的尝试不计通过；最终实际鼠标按下启动，QueryContinueDrag控制drop，效果Copy且附件收到。
  这验证Windows OLE到WebView/ACP路径，不泛化为资源管理器拖拽源。剪贴板图片会重编码，不要求与源PNG逐字节相同。
- 真实中文输入法组合中Enter仅确认拼音、接收轮数不变，下一次Enter发送；另一轮空格选出“你好”仍不发送，再Enter仅新增一轮。
  只覆盖本机当前输入法，不代表全部输入法。缩略图/拖图和文件结果窗口截图由主代理查看；一次屏幕区域抓图错位已回收，后续用窗口句柄捕获。
- 真实DSH由已安装DeepSeek Harness进程接续新建合成会话；图片回复包含AT 7316/蓝色，但明确是对图片描述的转述，不计原生模型视觉通过。
  @补全选择“设计 文档/接口 约定.md”保留空格/中文；glob/read工具实际读取合成目录文件并返回AT-INPUT-FILE-9824。
  首次提示的@前无空白，未触发补全，由DSH查找文件；随后另用带空白的@触发补全并发送，分别记录，不混称同一次操作。
- 原生延迟读回调/失败发送竞态、长时/重载未在实机再造，沿用组件回归，不能称全部第三轮场景均已原生覆盖。
  非阻塞建议保留：清空/移除时增加abort不立即结束Promise的迟到错误回归，已在PR记录。
- 所有测试标签/CLI退出，测试WebView缓存、执行器及空恢复记录/锁核对路径后移入回收站。日常51d560c恢复PID26648、0标签，EXE摘要不变；
  项目/定时任务摘要不变，历史新增合成会话；主任务账本idle revision16。不读取原剪贴板或真实对话，不改变全局模型配置、不登记外部项目。
- 证据E:/AgentTerm-packages/20261129-e344986/acceptance/acceptance-evidence.json，verify-acceptance.py交叉断言通过。
  最终文档CI与配置增量/证据独立复核以PR #115为准；未合并、发布或覆盖日常安装。

## 2026-11-29 · DSH 第三轮输入与附件

- 新增输入回归修复前13条中9失败4通过；额外会话回执回归复现旧发送失败提示进入新会话。
  修复后18条输入组件、2条旧发送回执和既有28条共48条通过，Vitest单worker且禁文件并行。
- 覆盖延迟读取/失败、清空/移除/卸载、旧成功/错误回调、并发4张限额与选择顺序、类型和6MB限制、
  上传/粘贴/拖入、隐藏后切回保留草稿和图片、失败重试、发送期间继续编辑、成功仅清本次内容。
  组合事件/229键码不发送、不执行补全或向父组件冒泡Esc；普通Enter去重，Shift+Enter与多行文本保留。
- 含中文/空格路径只验证补全后的原文文本传递，不声明结构化文件附件或DSH实际读取成功。
  旧发送成功/失败回执不清新会话草稿、不写新会话错误、不改变新会话上翻位置。
- 移除图片归属保护后，迟到回调回归准确失败；finally逐字节恢复后18条输入回归通过。
  旧图片用例改为等待真实FileReader产生预览，不能把新出现的“读取中”占位当作读取完成。
- 本地定向TypeScript、ESLint、Prettier、diff与项目契约检查；完整三端CI和顺序独立只读复核以本轮PR回执为准。
  证据在backups/dsh-input-attachments-20261129，包括baseline、send-switch-baseline、focused、mutation、restored。
- 本轮没有操作日常应用或真实DSH会话，没有模型调用、剪贴板读取或刷屏测试。真实Windows输入法、
  原生粘贴/拖拽/收图、重载和长时仍未验；未合并、打包、发布或更新安装。现有51d560c日常版保持。

## 2026-11-29 · 前两轮 DSH 改进合并与日常安装

- 用户明确同意执行交付。#113以原head 2b5192e合并为a15e88c；#114改目标为main，核对仍9文件差异后，
  以原head d6ff0ed合并为ac362b2。两次main检查46244745569/46244807309均成功，最终三端全部通过。
- ac362b2的完整Git树与已复核d6ff0ed一致；相对已验收包51d560c仅4份文档不同，产品源码一致。
  安装继续使用构建46242080939的既有NSIS包，没有重复编译、发起模型测试或发布Release。
- 旧版确认0标签/无定时任务/无CLI子进程/账本idle，按PID+启动时间+路径核对后退出。
  旧目录和快捷方式先备份至项目backups/dsh-delivery-20261129；NSIS静默安装退出0，目标E:/AgentTerm/app-51d560c。
- 安装EXE与已验收便携EXE仅3字节安装器标记UNK→NSS不同，其余逐字节一致；旧bad3ef5的EXE与卸载器均保持原摘要。
  桌面与开始菜单快捷方式均指向新目录；从桌面入口正常启动PID55172，单实例/响应正常/0标签、无CLI子进程，账本idle revision16。
- 安装前、安装后及启动后的项目/会话历史/定时任务文件摘要一致。本安装阶段未新增测试会话，
  前次专项验收新增的合成历史仍保留；不把此前测试全过程描述为历史未变。旧版本完整保留可回退。
- 证据E:/AgentTerm-packages/20261129-51d560c/installation/，含安装回执、二进制比对、快捷方式、数据摘要及启动记录。
  本次未重复功能验收，沿用同产品代码的既有实机证据；长时运行、实机重载仍未验。
  安装文档单独提交到codex/dsh-install-record，不混淆产品与文档提交；安装态只读复核以本次交付记录为准。

## 2026-11-29 · DSH 第二轮 Windows 阅读专项验收

- 用户要求验收后，固定产品提交 `51d560c`，三端完整CI `46241425902` 已通过；Windows构建
  `46242080939` 成功，便携EXE和NSIS包已下载，两份artifact SHA-256匹配GitHub，未覆盖安装。
- 真实Windows测试版配合静默合成ACP：工具/思考初始折叠、失败摘要可见；鼠标展开、Enter收起、
  空格展开通过，工具从执行中变为完成后保留展开，手动收起后最终回复不重开。思考手动展开保持，第二轮可继续。
- 应用“复制输入”“复制输出”和代码块复制后，Windows系统剪贴板逐字符匹配合成原文，长度43/26/20，
  包括中文、CRLF、制表符、尾空格及最后换行。仅在测试按钮确实改变剪贴板序号后读取，未读取原有剪贴板。
- 新建真实DSH合成会话并在测试版接回，子进程路径确认为已安装的DeepSeek Harness.exe。
  在原生界面请求只读取合成项目的reading-sample.txt，read工具完成且默认折叠，返回预期代码及AT-READING-REAL-OK。
  实际鼠标/Enter/空格展开收起通过，下一轮返回AT-READING-REAL-NEXT且工具仍展开。关闭后标签0，DSH进程退出。
- 真实DSH额外滚动尝试中，回复在上翻前已结束，未覆盖输出期间，不计通过。另用可控合成ACP在真实Windows
  执行中上翻，工具更新及最终回复后滚动仍为0%，点击回到底部变100%；这项为原生界面加合成输出的证据。
- 三张应用窗口截图已逐张查看，工具摘要、详情、错误和代码显示可读；首次键盘前台校验失败时没有发键，
  后续确认测试窗口在前台才完成鼠标/Enter/空格验收。没有因此修改产品代码。
- 测试结束后所有测试标签和进程退出；恢复记录/锁、合成可执行文件及三组WebView缓存核对路径后已回收。
  原bad3ef5正常环境恢复，单实例、响应正常、0标签，EXE摘要不变；项目与定时任务摘要不变，历史新增合成记录。
  不删除DSH合成会话历史，脚本和验收证据保留。主任务账本仍idle revision16。
- 证据目录 `E:/AgentTerm-packages/20261129-51d560c/acceptance/`；`verify-acceptance.py`交叉断言通过，
  汇总为`acceptance-evidence.json`。专项通过不代表长时运行、实机重载或所有DSH工作流已验；未合并、发布或替换日常安装。
  本轮只补文档，最终文档提交CI与顺序只读证据复核以PR #114为准，不混用包提交身份。

## 2026-11-29 · DSH 第二轮消息阅读

- 最小回归在修正测试定位后、修改产品代码前，11条中9失败2通过；确认工具自动展开、状态变化覆盖选择、
  失败摘要和复制入口缺失、代码复制归一化换行等问题。既有上翻暂停跟随与会话切换隔离保持通过。
- 实施后新增12条、既有消息6条和停止10条，共28条单worker回归通过；覆盖流式未闭合代码块、
  多围栏不串内容、原始CRLF/制表符/尾空格、失败状态failed/error、纯文本渲染与缺少失败详情。
- 将代码块复制临时改回展示文本，两条CRLF复制用例均失败；恢复原字节后12条新回归通过。
  TypeScript、定向ESLint、格式、diff和21文件契约检查通过；configure_project只生成proposal，未apply。
- 共享Chromium加载真实组件/样式，IPC与剪贴板接口均为合成替身。DOM点击验证工具/思考展开选择保留、
  折叠时失败原因可见、传给剪贴板替身的输出原文一致；380px容器内feed宽度/内容宽度均363px，
  新增输出前后scrollTop=80，主动回到底部成功。不是Tauri原生或真实DSH端到端验收。
- 页面visibilityState=hidden，常规点击等待、Enter操作和截图均未取得有效结果；不判为产品失败，也不计通过。
  初次交付时未验证实际键盘/鼠标、截图视觉效果、系统剪贴板、真实DSH桌面或长时间运行；后续专项证据见上节。
  临时测试标签已关闭，原业务标签保留，Vite服务已停止；合成脚本与结果作为证据保留。
- 证据目录：`backups/dsh-tool-reading-20261129/`，包括baseline/focused/mutation/restored和browser-evidence。
  完整GitHub质量门和顺序只读复核以本轮PR为准；基于PR #113，不自动合并、发布或替换安装。

## 2026-11-29 · DSH 停止与状态反馈第一轮

- 修复前 8 条新组件回归 7 失败、1 通过，复现重复取消、没有停止等待/超时提示、旧轮次错误干扰及审批状态不清晰。
  修复后新增 10 条与既有 6 条共 16 条单 worker 回归通过；另补迟到成功和切换到相同轮次 ID 的另一会话场景。
- 按钮、Esc、`/stop` 共享停止意图；补全列表 Esc 仅关闭列表。提交后保持 busy，10 秒无终态则提示尚未确认，
  不自动重发、杀进程或允许发下一轮。旧快照没有轮次身份时拒绝不明确的停止，提示重新接回核对。
- 原生快照增加可缺省的 `activeTurnId`、`cancelRequestedAtMs`；取消命令要求当前轮次 ID，
  在轮次锁内核对身份并将通知入队。只有队列明确拒绝时允许重试，入队成功不代表已写入管道或 DSH 已停止。
  原生取消时间支持 WebView 重载后继续等待；终态/退出清除，旧回执不覆盖新轮次，停止后不再接受审批。
- 新增 Rust 用例覆盖上述队列/轮次保护、快照序列化和审批终态清理；`f401512` 三端完整质量门 `46238159108` 成功，包括 Rust 编译和测试，未在本地全量编译。
- 反向移除前端取消去重保护后，单次取消回归准确报重复请求；恢复原字节后 10 条通过。
  本地 TypeScript、定向 ESLint、格式和契约检查通过。原生 Codex reviewer `01a22635-2374-7541-962a-ce542b7c4450` 对 `f401512` 首次 PASS，已关闭；非 Claude 回执。
  非阻塞建议：增加事件冒泡专门断言，防止取消去重掩盖 stopPropagation 变化，作为后续项记录。
- Windows 包构建 `46238462953` 成功，两个 artifact digest 匹配。真实 Tauri/IPC 搭配静默合成 ACP 程序，
  验证等待审批→允许→执行→正在停止→10 秒后尚未确认，未确认时发送禁用；收到迟到终态后发送恢复，
  同一进程第二轮回复 `AT-DSH-SECOND-OK`，状态文件记录 turns=2、cancels=1，结束会话后标签与合成进程均为 0。
- 第一轮测试程序在 prompt 前退出，不计通过；第二轮显式 UTF-8 后完成验收，但没有证明首次退出的根因。
  实机 Ctrl+R 因前台身份校验失败而未发送，不能声称重载已实测，相关保护仅有组件/Rust快照回归证据。
- 真实 DSH 单独走 ACP 协议：合成提示后只发一次取消，311 ms 返回 `cancelled`，同一会话下一轮返回预期标记并 `end_turn`，
  permissionRequests=0，进程已退出。它验证真实协议行为，与桌面合成程序验证分层记录，不合称真实 DSH 桌面端到端通过。
- 测试前核对日常实例无会话/CLI/定时任务、账本 idle；结束后恢复原 `bad3ef5` 单实例，EXE 摘要未变，
  项目/定时任务摘要不变，历史新增合成记录。恢复文件/锁、编译夹具和 WebView 缓存已回收，脚本与证据保留。
  证据：`E:/AgentTerm-packages/20261129-f401512/acceptance/acceptance-evidence.json`；补充文档 review 与最终 CI 以 PR #113 为准。
- 本轮只涉及 DSH 会话体验，不操作外部项目管理；先前误登记已撤销。日常安装仍为 `bad3ef5`，未自动合并、发布或安装本轮代码。

## 2026-11-29 · DSH 会话改进计划与 Esc 重复停止复现

- 仅阅读 ACP 会话组件、输入组件、类型、对应测试及原生停止/恢复分支，形成
  [DSH 会话改进计划](dsh-session-improvements.md)，未修改产品代码。
- 临时 jsdom 探针以 busy 快照挂载真实 `AcpSessionView`，在真实输入组件触发一次 Escape，
  断言 `acp_cancel_turn` 仅调用一次；结果期望 1、实际 2，单 worker 的 1 条用例按预期失败。
  输入组件与父面板均处理 Esc，普通停止分支没有阻止冒泡。现有测试仅验证发生调用，没有限制次数。
- 本次是组件层注入 IPC 的复现，无真实 DSH、模型或用户会话操作。探针保存至
  `backups/dsh-experience-plan-20261129/escape-probe.test.tsx` 后，源目录临时文件已回收。
  当前缺陷尚未修复，其他规划项为待验证目标，不宣称已复现或已交付。

## 2026-11-29 · 关闭超时新包验收与安装

- 包固定 `bad3ef5abccc81282b7557b6229207201362992f`：三端质量门 `46231801080`、
  Windows 构建 `46232812919` 均通过，两份 artifact SHA-256 与 GitHub digest 一致。
  用户授权后合并 PR #112 为 `bf678304d92f92092606bcc1ebacc50937ab838d`，
  已核对合并提交的产品源码与包提交一致；合并后三端质量门 `46234616570` 全部通过。
- 新包真实 Tauri/ConPTY 正常关闭合成 CLI，通过后标签 0、合成进程 0。
  第一轮 B 没有就绪记录，不计进程树验收；C 已就绪并成功关闭。
  用户指出刷屏后，立即停止输出夹具，后续改为只写本地状态文件；没有模型或网络调用。
- 暂停原生进程 28 秒的受控实验连带阻塞 UI Automation，未取得有效的 10 秒超时观测，
  不计为原生 IPC 故障注入通过，也不判为产品失败；独立辅助程序已恢复进程。
- 使用生产 `createSessionStore`、注入未返回 Promise 和真实计时器：首次 10005 ms、
  重试 10009 ms 返回；界面操作锁释放，可另开会话，等待中的 stop 只发 1 次。
  迟到回执保留两条原 ID，不调用 forget；再次手动关闭只移除目标 ID，另一条 ID 保留。
  独立复核先指出脚本仅计数不足，补齐 ID/命令参数断言并重跑后 PASS。
  这属于状态逻辑层测试，不代表真实 Windows 后台 IPC 永久阻塞的实机提示已验。
- NSIS 静默安装到 `E:/AgentTerm/app-bad3ef5`，退出码 0。安装 EXE 与已验便携 EXE
  仅安装器类型标记 `UNK`→`NSS` 的 3 字节不同，其余逐字节一致。
  桌面与开始菜单快捷方式回读正确，从桌面入口启动：单实例、响应正常、0 标签、无 CLI 子进程，账本 idle。
- 安装前后项目、会话历史、定时任务文件 SHA-256 全部一致；安装前的合成测试已新增历史记录，
  没有逐条核验既有历史，不将测试全过程说成历史未变。旧 `70f05fe` EXE 摘要未变，保留回退。
  合成恢复文件/锁、编译夹具与 WebView 缓存已回收；本机证据归档保留，不含凭据。
- 证据目录：`E:/AgentTerm-packages/20261129-bad3ef5/acceptance` 与 `installation`；
  源码和补充验收均为顺序原生 Codex reviewer，只读复核通过，非 Claude Code 回执。
  本轮没有改产品代码、全局模型/PATH、发布正式 Release 或合并文档 PR #111。

## 2026-11-29 · Windows 停止会话与后代进程实测

- 使用已验 `70f05fe` 的真实桌面、ConPTY 和 Windows 进程，执行本地 C# 合成 CLI；无网络或模型调用。
  `sessions.rs`、`tools.rs` 与关闭超时修复提交 `c9d5470` 完全一致，因此本段验证共用的原生停止实现，
  不代表已实机验证 #112 新增的前端 10 秒等待逻辑。
- B、C 两组均确认父→子→孙的 PID、父子关系、可执行路径和启动时间，且有持续心跳。
  从桌面关闭 B 并确认结束后，三进程均退出（含 UI 自动化开销，观察耗时 2148 ms），标签由 3 减为 2；
  C 三进程仍存活，孙进程心跳继续，未误停另一个会话。
- 让 C 父进程主动正常退出，约 254 ms 观察到父进程退出、约 5291 ms 观察到整组退出。
  子孙仍持有终端输出，清理时间与原实现 5 秒输出排空期限一致；随后关闭已退出标签，无需停止确认。
- A 根进程存在但未写出夹具就绪文件，没有建立可验证的三层树；不计作进程树验收通过。
  它经桌面确认关闭后退出，最终标签 0、合成进程 0，测试桌面只剩 WebView 子进程。
  A 的启动/就绪原因本轮未定位；也没有覆盖 Job Object 关联失败、脱离进程树或 OS 级阻塞。
- 测试前确认日常应用空闲、无定时任务且账本 idle；测试完成后关闭测试桌面，
  合成恢复记录/锁、编译夹具与测试 WebView 缓存移回收站。日常安装版 `E:/AgentTerm/app-70f05fe/agentterm.exe`
  已按普通环境恢复且仅一实例，程序摘要未变，项目和定时任务文件摘要未变，账本仍 idle。
  会话历史因合成测试新增记录；未逐条核验既有历史。测试脚本与合成证据保留。
- 两个就绪样例没有发现原生停止残留，不据此宣称所有进程残留问题已解决。本轮只补验证文档，
  没有改产品代码、合并、发布或替换日常安装程序。#112 仍待合并及对应新版本实机验收。

证据入口：`E:/AgentTerm-packages/20261129-70f05fe/native-stop-20261129/evidence.json`。
时间为取证观察延迟，包含轮询和 UI 自动化开销，不作为严格性能指标。

## 2026-11-29 · 关闭会话等待超时

- 停止、状态核对或输出释放任一 IPC 不返回，原前端会一直保持 `operation` 与 `closingId`，
  同时阻止其他会话的新建和关闭。注入未完成 Promise 后，4 条新回归均失败在等待 10 秒仍未解除关闭状态。
- 一次关闭流程共用 10 秒等待期限；超时保留标签，未确认停止时显示状态未知，释放界面操作锁。
  同一会话/命令尚未完成时，手动重试复用原请求；超时后的迟到成功或失败不继续发命令、不删标签、不修改另一关闭操作。
- 原生停止成功、快照确认停止或退出事件到达后，即使释放输出失败/超时也保持已结束，重试不再发送停止。
  新增 8 条回归覆盖三阶段超时、共享期限、重试复用、迟到回执和确认退出；相关 3 文件 57 项通过，单 worker。
  TypeScript、定向 ESLint 通过。故意取消尚未返回请求的复用时，回归检测到重复调用停止而失败，恢复原字节后通过。
  首次变异仅取消快照超时分支，仍被共享期限挡住，测试未失败，不计作有效变异验证。
- 这是前端等待和状态处理修复，不取消已发出的原生命令，不自动重试，不修改 Rust 进程树终止或系统锁。
  未复现真实 OS 进程卡死，不能宣称原生阻塞/进程残留全部解决；持续未返回的同一命令仍需等待或核实，其他命令也可能受原生锁影响。
- 基于 main `90f74a4`，仅改 `useLauncher` 与对应回归及文档。未改正在运行的安装版 `70f05fe`，没有新模型调用、打包或安装。
  完整三端质量门与顺序独立只读复核以本轮 PR 最终提交为准；本地未完整编译 Rust。

## 2026-11-29 · Windows 原生粘贴、重载与明确对话接续验收

应用构建固定为 `70f05fe8c85c887a7ead5c07ce741d4348461054`，版本仍为 `0.2.0-rc.18`。
本段为后补验收记录，不改变已测应用提交；下方两项修复的“尚未实机验收”是当时状态。

- [三端完整质量门 46212429129](https://github.com/SophiaData/AgentTerm/actions/runs/46212429129) 已通过；
  [Windows 构建 46213481375](https://github.com/SophiaData/AgentTerm/actions/runs/46213481375) 成功，TUI 本轮未构建。
  两份下载归档与 GitHub SHA-256 匹配，便携 EXE 与 NSIS 包保存在 `E:/AgentTerm-packages/20261129-70f05fe`。
- 在真实 Tauri/WebView/ConPTY 和系统剪贴板上验收。合成 CLI 收到正常粘贴；延迟渲染剪贴板返回前，
  焦点移到改名框，返回后焦点仍在改名框、旧文本没有进入 CLI，随后主动新粘贴正常。
  采用 `acceptance/paste-round-3/result.json` 与 `paste-summary.json`；前两次未满足前台/焦点取证条件，不计通过。
- WebView 重载后仍使用同一合成 CLI PID 9196，启动记录仅一条；重载后输入送达，Ctrl+C 正常退出。
  以 `native-reload-final.json` 为最终证据；早期读取过快得到的中间快照不作为失败或通过结论。
- 合成更新恢复记录包含一个明确 ID 和两个未知 ID：仅明确记录启动，未知记录保留且接续按钮禁用，新开按钮可用。
  新开按钮本轮只核对可用状态，没有再次启动；对应行为已有自动化回归。
- 创建两条仅含测试标记的真实 Codex 对话，退出测试桌面后重新启动并恢复两条明确 ID。
  ALPHA/BETA 各绑定一个 `resume <ID>` 进程，均未使用 `--last`；分别在桌面继续提问，各自回复原标记。
  命令身份与终端截图见 `real-resume-result.json`、`real-ALPHA.png`、`real-BETA.png`。
  通过桌面“关闭→确认结束”退出两条真实 CLI，最终标签数 0。
- 核对身份和空闲后关闭测试应用；本轮合成恢复文件、锁、测试 WebView 缓存与编译夹具移回收站。
  旧安装 `E:/AgentTerm/app-e62b99a/agentterm.exe` 已按普通环境恢复，只有一个应用实例；项目和定时任务文件摘要未变。
  会话历史新增本轮合成记录，未重写用户历史。测试脚本、合成结果和截图作为验收证据保留。
- 边界：恢复记录由测试脚本构造，没有执行安装更新流程、覆盖安装或签名验收；未测 macOS 实机、TUI、长时间运行及所有恢复竞态。
  没有替换快捷方式、发布或合并 PR #108/#109/#110。独立只读复核与最终文档检查以 PR #110 记录为准。

本机证据入口：`E:/AgentTerm-packages/20261129-70f05fe/acceptance/acceptance-evidence.json`；
安装包 SHA-256：`b0cc4592eb983684e849231ebfec9aab47843a0c3b7b0f59f4d8b3a82332fbb9`。

## 2026-11-29 · 更新恢复必须绑定明确对话

- 用户确认优先检查会话恢复。本轮定位到更新恢复入口允许缺少 `cliSessionId` 的记录传入 `resume: true`，
  原生 Codex 参数会退回 `resume --last`；同项目多条未知记录可能接续同一个最近对话。
- 修复前新增回归 9 失败、1 通过：4 种缺失值在启动层未拒绝，4 种缺失值仍启用恢复按钮，混合列表批量启动了全部三条记录。
- 修复：单条与批量更新恢复要求非空白对话 ID，缺少时不启动、不消费记录；UI 提示新开终端。
  统一前端启动函数再次检查，拒绝未知身份的 resume；明确 ID、标题、项目目录原样传递，新开终端仍可用。
- 本机 `pnpm exec vitest run src/App.recovery.test.tsx src/App.test.tsx src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx src/updates/updateHelpers.test.ts --maxWorkers=1 --no-file-parallelism`：5 文件、52/52 通过。
  包含 WebView 重载接回的既有 store 回归、已退出会话不复活、缺失 ID、批量跳过、启动失败不消费和新开终端行为。
  TypeScript 和定向 ESLint 已通过；完整 CI、格式与独立只读复核以本轮 PR 最终提交为准。
- 边界：本轮为 jsdom 与注入命令的测试，没有运行真实 CLI、读取真实对话、操作已安装程序或更改用户恢复数据。
  Rust 启动参数函数保留原有调用能力，桌面恢复入口和统一前端启动层不再发出缺少 ID 的 resume 请求。
  不宣称所有恢复故障或重复启动场景都已解决；本轮基于 PR #109 的 `36221ac`，未自动合并、发布或安装。

## 2026-11-29 · 终端失焦后取消延迟粘贴

- 用户选择优先优化终端与会话稳定性，本轮先收敛到同一会话内移开输入焦点的竞态。
- 复现：发起系统剪贴板读取，在读取返回前点击会话名称输入框；原实现仍向终端粘贴并调用 focus。
  两条 jsdom 回归分别覆盖停留在名称框、离开后又回到终端，修复前均失败在旧文本被粘贴的断言。
- `TerminalView` 在终端 host 失去焦点时使当前剪贴板请求失效，复用原有 revision 机制。
  测试确认旧内容不送出、不抢焦点、不重连，之后主动发起的新粘贴正常。
- 本机 `pnpm exec vitest run src/terminal/TerminalView.test.tsx src/terminal/terminalClipboard.test.ts src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx --maxWorkers=1 --no-file-parallelism`：4 文件、61/61 通过。
- 本轮不更改进程停止、会话恢复或调度逻辑；尚未执行真实 WebView/系统剪贴板验收，不声称覆盖所有输入问题。
  完整质量门、类型/静态检查与顺序只读复核以本轮 PR 最新提交证据为准。
- 基于撤回协调功能的 PR #108 提交 `92f5c17`，采用后续分支；不自动合并两项改动，也未替换已安装程序。

## 2026-11-28 · 从 AgentTerm 撤下 DSH 协调功能

本次仅撤下 #105/#106 的协调功能；应用与构建配置恢复到引入前的 `26bb5486` 基线，
保留原有 CLI/DSH ACP 会话、任务记录、定时任务和进程管理。移除专属测试及 companion 构建后，
质量门从 16 项回到原有 14 项，不减少保留功能的测试。

- 备份：`backups/remove-dsh-coordination-20261128`；已逐文件核对摘要，撤下文件移入回收站。
  协调设计稿另有 Git 分支 `codex/dsh-workflow-plan` 和本次备份，不再作为 AgentTerm 交付内容。
- 旧协调服务 PID 51248 的路径/启动时间匹配原记录；接口只有已验收任务、无 worker，账本 idle。
  服务已停止，运行数据库、任务结果及已安装桌面保留。没有用清库处理未知状态。
- 本机 `pnpm exec vitest run src/App.test.tsx src/terminal/useLauncher.test.ts src/terminal/SessionWorkspace.test.tsx --maxWorkers=1 --no-file-parallelism`：3 文件、40/40 通过。
  TypeScript、App ESLint、定向格式、configure_project 只读建议、verify_project（21 文件）及 diff 检查通过。
- 7 个接入/构建文件逐字节等于引入前基线；21 个协调专用文件已移出。ACP、session、TaskWorkbench、账本和进程管理直接依赖未改。
  本次为功能撤回，没有新行为实现或新增镜像测试。完整三端质量门和顺序只读复核以撤回 PR 最新提交结果为准。

下方 DSH 协调、双确认和安装记录均是撤回前版本的历史证据，不代表当前源码仍提供协调功能。
当前安装版 `e62b99a` 仍有旧入口，需另行构建和安装新包才会反映本次撤回。

## 2026-11-28 · e62b99a Windows 安装与启动

- 用户“能安装吗”授权后，核对旧实例身份、全部子进程仅为 WebView、共享账本 idle。
  关闭窗口只隐藏到托盘；再次核对空闲后结束旧进程。旧程序及快捷方式已备份到 `backups/windows-install-20261128`，原程序目录保留。
- 已校验的 NSIS 包使用 `/S /UPDATE /D=E:\AgentTerm\app-e62b99a` 安装，退出码 0；安装登记与程序版本均为 `0.2.0-rc.18`。
  安装后程序 SHA-256 为 `ffb72e705a90696da178b968b910f73ec24800c73f90a86887ca3b05fa601437`。
  与同构建 npm EXE 逐字节比较，仅偏移 10970024–10970026 的 Tauri 包类型标记由 `UNK` 变为 `NSS`；其余字节完全一致。
- 安装器保留旧快捷方式目标，已备份后把桌面和开始菜单两处 AgentTerm 入口更新到新目录，并回读确认。
  新实例 PID 41916、程序路径匹配，窗口可见且正常响应；Windows UI Automation 只定位 `DSH 协调` 按钮，确认可见且可用。
- 安装证据：`E:/AgentTerm-packages/20261128-e62b99a/install-evidence.json`。
  本次只验收安装、启动及入口呈现，没有启动真实代码任务、升级 DSH 服务数据库、发布或把原生对话全流程标为通过。

## 2026-11-28 · e62b99a 本机验证与 Windows 测试包

产物源码固定为 main `e62b99afd612d2102f0c2ad9bc05ce52fc31c9bf`，版本仍为 `0.2.0-rc.18`；
目录名携带提交，不能与较早 rc.18 包混同。本段为后补验证记录，不改变应用构建提交。

- 本机 `pnpm dispatch:test`：24/24 通过；面板和桌面入口两文件 Vitest：12/12 通过，单 worker、无文件并行。
  版本一致性检查通过。完整三端16项检查使用已完成的 [main CI 46144133504](https://github.com/SophiaData/AgentTerm/actions/runs/46144133504)，本地未完整编译 Rust。
- [Windows 构建 46145466765](https://github.com/SophiaData/AgentTerm/actions/runs/46145466765) desktop、TUI 全成功；
  下载 NSIS 安装包、桌面 npm 包与 TUI。npm 内桌面程序提取后核对平台/版本、PE x64；NSIS 为正常 x86 引导程序。
- 三份 GitHub 构建 ZIP 与平台提供的 SHA-256 一致，解压文件与验证后的 ZIP 字节一致。
  配套原生组件来自同一提交的 Windows 质量门 artifact 15263088003（debug 构建），归档摘要也通过核对。
- 独立 DSH 运行目录含服务源码、原生组件、配置示例、启动脚本与说明，无 npm 安装步骤、无账号凭据。
  运行 ZIP 解压内容和五项交付文件 SHA-256 全匹配；TUI 本机 `--version` 返回 `agentterm 0.2.0-rc.18`。
- 从配套运行目录导入服务/worker，实际下载的原生组件监督 Git、合成 Node 执行器和固定外部断言；
  完成双确认→独立 clone→提交→验收→确认释放。任务 `e1e9f5dc-888a-4b20-b6d1-b5b3aed4bc46` 最终 accepted，
  执行器启动一次，结果绑定约定版本，源仓库未改，真实主任务账本回到 idle/revision16。
  此次执行器是合成 Node 夹具，不声称新增真实模型调用。旧任务记录保留，没有迁移既有数据库。
- 本机旧 AgentTerm 实例仍运行，未结束用户会话、未覆盖安装、未启动新桌面或声称 GUI/安装验收通过。
  原生闭环日志和证据在 `E:/AgentTerm-packages/20261128-e62b99a/native-smoke/evidence.json`；
  交付目录 `E:/AgentTerm-packages/20261128-e62b99a/release` 含五项产物、SHA256SUMS.txt 和 release-manifest.json。

本轮仅测试和打包，没有 GitHub Release、安装、远程部署或开机自启。交付清单与独立复核另存同一打包目录。

## 2026-11-28 · 第二阶段第一项：开工约定双确认

基于已合并的 PR #105 / `924d475`，增加方案确认→Claude Code 三份约定→约定确认→派发。
数据库 v1→v3 保留旧任务，新任务强制新协议；旧 worker 不领取新任务。执行仍为单个 Codex 任务，
前后端独立执行、子代理和三轮返工未在本次实现。

- Node 派发回归合计 24 项通过（17 项既有回归迁移至双确认、7 项约定回归），单线程。
  覆盖缺约定/未确认拒绝领取、版本绑定、历史保存、生成中断重启、迟到响应、换版撤销排队、
  已领取锁定、旧数据库兼容、HTTP 回执丢失、watch 恢复以及 Claude 输出结构与禁用工具参数。
- 真实 Git 夹具检查执行提示含完整约定和 hash，交付结果包含对应 revision/hash；失败验收仍拒绝通过。
- 面板 DOM 11/11 通过，新增双确认、版本变化后按钮更新、纯文本展示与排队撤销操作；
  TypeScript、定向 ESLint 通过。移除约定 hash 核对后，对应回归因 Missing expected exception 失败，恢复后通过。
- 本机 Claude Code 原生入口只生成合成约定，未调用它开发项目。首次简单输入通过；完整方案试跑首次
  生成未完成，重试获得 success 但正文非有效 JSON。改用 CLI `--json-schema` / structured_output 后，
  原任务 `462f8015-ff40-47ec-bd03-0d1aa98b342e` 恢复通过，未新建任务绕过失败。
- 真实 DSH 生成拆分方案，真实 Claude 生成三份约定，程序模拟人工确认，仅用于合成验收；
  未确认不能领取、服务重启保留约定、换版撤销 queued、旧确认拒绝均通过。第二版是基于真实输出的
  合成修改，用于确定性版本测试，不冒称第二次真实模型生成。最终 agreement_review，代码执行器启动 0 次。
- 证据在 `E:/AgentTerm-dispatch/agreement-20261128/smoke-evidence.json`、smoke.sqlite；
  失败类别保存在 backups/dsh-agreement-gate-20261128/pre-schema-attempts.json，无模型原始错误或凭据。
- configure_project 只读建议、verify_project（21 文件）与 diff 检查通过；本地未运行完整 Rust 编译。
  最终提交的三端 16 项质量门与独立只读复核结论以本次 PR 为准，不能用前一 PR 的 CI 代替。

约定语义正确性仍须人工检查；本项不自动扫描整个项目或执行模型生成的验收命令。
未迁移正在运行的第一阶段服务，未合并、安装或发布本次改动。

## 2026-11-28 · DSH 派发 AgentTerm 真实面板修复

用户确认方案后，任务 `665b50ea-0b7c-4eb9-a14a-387c3d728117` 从 proposed 进入执行，
基线 `865d909ccad98156e82dc85e2cf8f37bbe3cd038`。真实 Codex 在独立 clone 只修改
`services/dispatch/dashboard.js`、`src/DshDispatchDashboard.test.ts`，提交
`09e45533bcdb5bee0e65c36c3809615c3a0f8b7c`；PR 分支工作树接入为 `7f65835`，
随后仅调整测试断言折行并补交付记录。PR #105 尚未合并。

- 固定外部验收先在基线得到 2 failed / 1 passed，修复后 3/3 passed；覆盖汇总与交付证据共存、
  失败原因保留、无汇总显示、防 HTML 注入与验收结果摘要绑定。该验收脚本不在执行允许修改范围内。
- 仓库面板回归 8/8 passed（单 worker），TypeScript、定向 ESLint 通过；初次格式检查发现一处折行，
  主代理只修该格式。完整质量门以 [PR #105](https://github.com/SophiaData/AgentTerm/pull/105) 最新检查为准。
- 共享浏览器读取真实任务面板：同时存在“DSH 汇总”“原始执行结果”，完整 commit、workspace、
  验收命令与原始结果 JSON 均可读，原始文本与接口 result 一致；没有点击最终验收按钮。
- attemptId `685c6588-b051-4d1f-af8e-5528c46de068`；进程证据中 Codex 只启动一次，交付 clone 干净。
  worker 已停止，任务仍为 awaiting_review，主任务占用保留，等待用户确认。
- DSH 已保存汇总，但把“一条验收命令”误称“一条测试”，也对独立 clone 路径提出不必要疑问；
  程序证据和本节明确 3 个固定用例，人工可同时查看原始结果。本轮不扩展修改协调提示词。
- 运行证据：`E:/AgentTerm-dispatch/agentterm-pilot-20261128/run-evidence.json`；固定检查输出在同目录
  `fixed-check-output.txt`。本次按用户更新后的 D2 顺序进行只读复核，结果随 PR 正文记录。

本轮未改全局模型/权限配置、未发布或安装；成功执行不代替用户最终验收和代码合并授权。

## 2026-11-28 · DSH 本机协调第一阶段

协调者 DSH 使用 DeepSeek，Codex 按用户本轮授权使用账号默认模型；未修改全局模型配置。
Node 定向回归 17/17 通过（单线程）：独立 CLI 环境、持久队列、双连接互斥、一次性许可、回执丢失补传、
执行端重启、结果版本、原生停止门禁接口、ACP 夹具与真实 Git 隔离交付。
真实 Git 用例同时验证失败验收、配置变更拒绝、验收篡改工作区拒绝及源仓库不变。
临时把服务端启动许可改成可重复发放后，对应回归因 `true !== false` 失败；恢复后通过。
前端入口定向 1 passed、TypeScript、ESLint、Rust fmt、模板验证与 diff 检查已通过。
应用初版 `8659ad3` 的 [三端质量门 46106595030](https://github.com/SophiaData/AgentTerm/actions/runs/46106595030)
全部通过 16 项检查；后端 Windows/macOS/Linux 254/256/257 passed、各 4 ignored（既有子进程入口），TUI 18/20/20。
Windows 原生组件 SHA-256 `cc7ead726f67fe2e894bb0dc3861449741b064e380a24e0b5cbf586b34c1337a`。
随后实机发现独立 Codex 未启用 Windows 沙箱后端时降为只读，继承桌面 IPC 又导致 Core 包身份错误；
单次配置 unelevated 并隔离桌面环境后真实写入成功，未修改全局配置、模型或关闭沙箱。
最终补丁三端检查以 [PR #105](https://github.com/SophiaData/AgentTerm/pull/105) 当前提交为准。

Windows 完整合成验收（Node 24.18.0 / Codex CLI 0.172.0 / DSH DeepSeek）：

- 首轮失败被固定断言捕获；DSH 汇报失败，停止 worker 后核对原生停止记录，人工测试入口放弃，保留失败结果。
- 第二轮任务 `5506da24-b189-42f3-81b3-864cbc83da6b`：DSH 建议→面板按钮事件确认→真实 Codex→提交 `6236064359c63406aadafddb7f6c9e4d25826e8e`→固定验收。
- 基线 `76b5c63db3d0beda6eef10f95065f0b9ffd53f31`；变更仅 `src/value.txt`，内容字节 `646f6e650a`，提交与工作区核对一致且干净。
- 执行中关闭任务服务，执行端先存 `finished / delivered=0`；恢复后 `delivered=1`，attemptId 仍为 `ba35a0db-36c3-4707-8e30-c76f32070994`，进程身份记录中 Codex 启动次数为 1。
- DSH 汇总保存后，通过页面按钮事件确认合成任务，最终 accepted，主任务账本回到 idle。运行证据在 `E:/AgentTerm-dispatch/acceptance-20261128/acceptance-evidence.json`。
- 共享浏览器后台标签的普通点击等待稳定超时，实际用按钮 DOM 事件完成；不把此项写成物理点击或完整桌面交互通过。刷新保留原按钮避免焦点丢失，新增对应 DOM 回归。

用户真实项目、长任务、远程认证/服务器部署、开机自启、前后端多 Agent 与三轮返工仍不在本阶段验收范围。
主代理按仓库规则串行自审，未调用独立评审代理，不记录独立 cc PASS。

## 2026-11-28 · PR #103 复审修复

基于 `b5949f099f17b4cb9a72d64eb2404bb3b1bf2174`，在独立分支修复六项问题：

- 历史关联同时核对记录与 CLI 候选的唯一性；存活或跳过绑定的记录也参与歧义检测。
  回归覆盖先启动仍存活、后启动先退出、记录倒序及一个窗口内多个候选。
- ACP 退出等待使用短锁轮询，允许停止操作取得进程句柄；子进程回归检查锁可用。
- 启动前持登记锁，直到 Start 与 live handle 就绪；快速绑定/退出子进程回归强制制造竞争。
- 审批采用有界 FIFO，发送队列拒绝时保留请求，容量溢出与轮次结束明确取消。
  回归核对请求顺序、原始 ID、选项校验和重试。
- 发送回执只清除未变化的草稿及本次附件，保留期间新增内容；回归覆盖成功与失败。
- 路径断言按运行平台验证，Windows 仍检查扩展路径前缀剥离，Unix 检查本机路径。

本地验证：`AcpSessionView.test.tsx` 6 passed（单 worker）、TypeScript、定向 ESLint、
Rust fmt、差异检查及 `verify_project.py` 通过。临时去掉草稿版本保护后，
新增用例 1 failed / 5 skipped；恢复后 6 passed。没有执行本地完整 Rust 编译。
应用提交 `a748ad7e43bd7f9cb334886f387e1f649afec0b9` 的
[GitHub 三端质量门 46043783477](https://github.com/SophiaData/AgentTerm/actions/runs/46043783477)
全部成功，三端均完整执行 `pnpm check` / `run_quality.py` 的 14 项检查。
前端各 23 文件 / 196 passed；Rust 后端 Windows 252、macOS 254、Linux 255 passed，
各 4 ignored；TUI 分别 18、20、20 passed；模板契约各 15 项通过。
新增停止、登记竞态、审批与历史关联回归均在三端通过。
[修复 PR #104](https://github.com/SophiaData/AgentTerm/pull/104) 最终提交 `923fa98` 的
[三端检查 46044460574](https://github.com/SophiaData/AgentTerm/actions/runs/46044460574) 也全部成功。
用户随后明确授权合并；#104 已于 2026-11-28 合入 #103 分支，合并提交 `df5d8fe` 的文件
与 `923fa98` 一致。最终进入 main 的提交与三端检查见 [PR #103](https://github.com/SophiaData/AgentTerm/pull/103)。

主代理串行审查实际差异与对应证据通过；这不是独立评审或独立 cc PASS。新增 ignored 用例仅作为
父测试调用的本地子进程入口。测试使用合成数据，不读取真实 CLI 对话。
历史绑定仍依赖目录与时间候选，有歧义时保留未绑定；不声称能证明进程级来源。
真实 CLI、桌面交互、打包与安装未验；合并授权不扩大为发布或安装授权。

## 2026-11-26 审查遗留项闭环

在可靠性修复之后，继续闭环技术债台账：移除无生产调用方的旧组件与仅测自身的测试；会话历史结束事件首次胜出且保留输出字节，显式停止不再被迟到事件覆盖；绑定写入前复核会话存活；定时面板改为单锁快照命令，文件搜索空查询复用原状态；npm 打包固定 vendor 名并加启动器一致性契约校验，发布装配支持可选 macOS 资产；补工作台迟到轮询竞态回归。TD-3～TD-6 转为已清，TD-1 签名公证与 TD-2 SIGKILL 守护因外部条件保留未清。

`pnpm check`：14/14 通过。前端 Vitest 166 tests；Rust AgentTerm 233 passed / 3 ignored，TUI 18 passed。前端用例数较上一轮减少，原因是移除了两个旧组件各自仅测自身的测试文件；现行界面仍由 DOM 交互测试覆盖。

## 2026-11-26 可靠性审查修复

本轮在审查分支上修复并回归验证以下行为：同一会话 ID 的并发启动预留；每日任务在 DST 回拨时不重复执行；停止定时任务按任务 ID 校验；受控派发轮询成功后清除暂态读取错误；敏感赋值输入不自动写入会话标题；旧会话/目录响应不覆盖新状态；TUI 项目配置保存失败回滚；损坏 TUI 配置明确报错并阻止覆盖。

`pnpm check`：14/14 项通过。前端 Vitest 21 文件、174 tests 全部通过；Rust AgentTerm 232 passed / 3 ignored，TUI 18 passed；TypeScript、ESLint、Prettier、Rust fmt、Clippy、Vite build 和模板契约均通过。验证使用 Windows 和单 worker/单测试线程；未执行本次改动的真实桌面 GUI、其他平台、打包与安装验收。

## rc.14 发布、安装与验收（2026-11-25～26）

固定应用代码 `286cc0a913cbef3a060bed6e07312d497e3eb0b8`，PR #90 / #91 / #92 已合入。
[测试版 Release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.14)
的 tag 指向该提交，8 个附件的 GitHub SHA-256 与本地文件逐项一致；正式签名边界不变。

- 最终 PR 质量门 `45604820281`、合并质量门 `45605537210`：Windows/Linux/macOS 均通过
  14 项检查，前端 21 文件 / 168 tests；Rust 分别 230 / 234 / 233 passed、各 3 ignored
  （子进程测试入口）；TUI Windows 15、Linux/macOS 17 passed。
- 构建 `45605548338`：Windows x64 NSIS、macOS arm64 DMG、双端 TUI 与 Windows npm 包通过。
  旧候选构建 `45599308430` 取消、`45604056496` 失败，均不作为交付证据。
- Windows 正常退出旧 rc.13 及其 CLI 后，以 `/S /UPDATE /D=E:\AgentTerm\app-3bd6552`
  覆盖安装，安装器退出 0；版本 `0.2.0-rc.14`，桌面和开始菜单快捷方式仍指向同一目录。
  安装器 SHA-256 `2e7770a438e119118ef534e71f368c31faccd1e7793fc8768ddb7b3fb58f527c`。
  安装后 EXE SHA-256 `c5aa880f8abb33e0b1f24606e93bb70ff16c6cf3214e5309b98e0c4b87385ad7`；
  与独立 EXE 逐字节比较，仅 Tauri bundle marker 的 `UNK` → `NSS` 三字节不同，符合 NSIS 包装。
- 新版“检查更新”实际显示“当前已是 0.2.0-rc.14”。定时任务面板正常打开，当前有效记录 0 条；
  安装前后真实文件摘要均为 `692c596fc6093e10dc75e42039d3746ab4136870c0dc2a455100833168a399bb`。
  rc.7/rc.8 记录读取、更新和重载由本次三端回归验证，没有往真实文件注入测试记录或启动旧任务。
- 11 月 25 日首次原生验收因 Windows 锁屏受阻，`OpenClipboard` 返回 Win32 error 5；
  11 月 26 日用户解锁后，在同一个已安装的 rc.14 包补验通过，没有修改应用或重建包。
  真实 ConPTY 本地程序精确匹配中英文、emoji 和 bracketed paste 起止标记：Ctrl+V、
  Ctrl+Shift+V、粘贴按钮各送达一次，共 3 次；选区 Ctrl+C、Ctrl+Shift+C、复制按钮各
  完成系统剪贴板复制后粘贴回终端，共 3 次，均未误中断。清除选区后 Ctrl+C 送达 `0x03`，
  测试程序退出，界面显示“已退出：Success”。结果为 `pasteCount=3`、`copyCount=3`、
  `interruptReceived=true`。测试仅处理合成文本，不调用模型，不读取用户原有剪贴板内容。
  自动键盘事件只在确认 AgentTerm 为前台后发送；抢焦点的尝试没有输入，不计入通过次数。
- 测试程序已退出并归档，应用按普通 PATH 重启，仅保留一个 AgentTerm。重启后再次点击
  更新检查显示当前已是 rc.14；安装 EXE 与旧任务文件摘要和上方发布安装证据一致。
- 主代理串行自检：代码、权限、异步失效与失败路径、变异回归、固定提交 CI、发布摘要和安装
  及原生剪贴板证据已核对，本轮工程交付验收通过；不称独立审核或 cc PASS。
  macOS 真机交互和正式签名仍属原有边界，不计入本轮 Windows 交付通过范围。

证据位于 `E:\AgentTerm\runtime\rc14-acceptance`；安装包与校验清单位于
`E:\AgentTerm\runtime\rc14-package-286cc0a\release`，备份在项目 `backups/rc14-*`。
补验结果文件为 `clipboard-native-result-20261126.json`，截图为 `unlocked-exited.png`、
`unlocked-normal-latest.png`，测试程序与脚本归档在验收目录的 `probes-20261126/`。

## rc.14 输入异常修复过程（2026-11-25）

追加复制粘贴修复：旧版没有自定义 xterm 键盘处理，默认 Ctrl+C/V 发送控制字符；
新增官方文本剪贴板接入和按钮。单元回归覆盖快捷键、中断语义、空选区、重复按键、
异步读取期间切换/结束/封锁/销毁、错误脱敏与重试；组件测试核对按钮和原生插件接线。
本机单 worker 剪贴板、组件和传输测试共 36 项通过；移除读取完成后的输入状态核对后，
对应封锁回归确实失败，还原后重跑。Rust `cargo check --lib` 通过；尚未读取用户剪贴板。
旧构建 `45599308430` 已取消，最终包必须绑定包含本次补修的新提交。
PR #91 和合并提交 `bd50a17` 的质量门 `45602255637` / `45603080248` 三端通过，
但打包 `45604056496` 发现 Rust 插件 2.3 与 JS 插件 2.5 不兼容；旧质量门没有核对此约束。
统一 2.5.0，并在 `check-release-config.mjs` 校验所有 Tauri 插件前后端主/次版本；
打包 Node 同步到项目要求的 22.22.2，不能将本次失败构建标为通过。

针对下方 rc.13 复审确认的三项缺陷修复，保留原始失败证据，不改写历史结论。

- 写入：超时立即封锁通道，待执行请求不再写入，每个 4 KiB 系统写调用前检查期限与封锁。
  快照新增 `inputBlocked`；重连不能解除封锁。已经进入系统调用的字节不可撤销，结果按未确认处理。
- 容量：CAS 原子预留 1 MiB 预算，RAII 释放，队列拒绝、成功、失败、超时后取消均有对应路径。
- 粘贴：记录每次输入批次是否已有分块成功；首次容量拒绝仍为非致命提示，部分送达后拒绝则
  调用后端 `block_session_input`，输出持续可读，后续输入及重连后输入均被拒绝。
- 本机单 worker 定向验证：前端传输 15 项通过；会话后端 42 passed / 1 ignored。
  ignored 是由父测试调用的本地子进程入口，原有 ignored 未更改。
- 新增回归覆盖：超时后的排队请求/剩余分块取消、重连封锁、并发预算不超限、失败释放预算、
  原生系统管道不读 stdin 后的超时与退出回收、部分粘贴失去结束标记后的封锁、销毁后的迟到回调。
- 主代理串行自检：TypeScript、Clippy `-D warnings`、治理契约与差异检查通过。
  临时恢复部分粘贴的错误放行条件，新增用例 1 failed；还原修复后传输 15 passed，
  证明回归能够检出本次缺陷。没有执行全量本地构建，完整质量门交 GitHub。
- 验收边界：原生系统管道测试不调用模型；尚不能替代真实 ConPTY、Unix PTY 和 GUI 粘贴验收。
  完整质量门与打包以本次 GitHub Actions 结果为准，待补入发布和安装证据。

## rc.13 异常输入路径复审（2026-11-25）

主代理顺序自检，结论 **CHANGES_REQUESTED**。审核绑定 `main@15d6765`，
运行代码对应 `3bd6552`；本次仅检查 rc.13 终端写入、分块粘贴、停止与重连的直接路径。
应用代码未修改，未将历史 CI 通过扩大为异常路径通过。

| 级别 | 结论                                                       | 源码证据                                                                             | 复现证据                                                                                                                                 |
| ---- | ---------------------------------------------------------- | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------- |
| P1   | 写入超时只结束等待，过期请求稍后仍会写入，通道继续接受输入 | `sessions.rs:188` 超时不关闭通道、不取消请求；`:130` 写线程不检查请求是否已经超时    | 先后两次输入均在 5 s 后报错，释放测试写端前收到 0 条，释放后收到 2 条；`closedAfterTimeout=false`，后续输入仍被接受                      |
| P2   | 1 MiB 积压限制在并发输入下失效                             | `sessions.rs:167` 的 load/判断与 `:176` 的 fetch_add 分离；`:124` 使用无界 mpsc 通道 | 同一轮并发调用中，两条各 768 KiB 输入均被接受，实际排队 1,572,864 bytes，超过 1,048,576 bytes 上限                                       |
| P2   | 粘贴中途遭后端积压拒绝时丢失结束标记，却继续接受键盘输入   | `sessionTransport.ts:181` 直接清队列并仅回报非致命提示，未处理已经发送的前缀         | 对 98,012 bytes 的 bracketed paste 在第 2 块注入拒绝，已有 16,382 bytes 发出；开始标记已发、结束标记丢失，状态仍为 ready，后续回车仍发送 |

验证方式：将未改动的 `SessionWriter` 源码块抽取到仅依赖标准库的 Rust 探针，
用本地门控写端控制阻塞；前端由 TypeScript 编译器加载真实 `sessionTransport.ts`
及 `offsetStitch.ts`，在 IPC 边界注入背压。并发只发生在复现同一竞态的探针内，
没有并行执行其他任务、使用子代理或调用任何 AI 账号。

正常路径对照：同样 98,012 bytes 的中英文/emoji 粘贴在无拒绝时完整送达，
开始/结束标记均保留；原来的 64 KiB 单条拒绝问题已改善。

证据目录：`E:\AgentTerm\runtime\rc13-review-20261125`。
`writer-results.jsonl` 记录超时与并发结果；`frontend-results.json` 记录正常与异常粘贴结果。
源码抽取的 SHA-256：`c90f47b882f16f3ab1e9269f7e71ff14397d2587c6ad52c6bd014b3657f9fb2e`。
探针脚本与程序归档到该目录的 `probes` 子目录，保留复现材料。

待处理：超时后隔离未确认写入并取消尚未执行的请求；原子预留积压预算；
对已部分送达的粘贴提供明确恢复状态，不能直接按普通拒绝继续输入。
本轮未做真实 ConPTY/Unix PTY 和 GUI 粘贴验收，不宣称独立 cc 门禁 PASS。

## v0.2.0-rc.13 终端写入与大段粘贴（2026-11-25）

修复 issue #87、#88，两条均为 P1。

| issue | 根因                                                                                                                                                      | 修复                                                                                                                                            | 回归                                                                                                                                                                                  |
| ----- | --------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| #87   | `SessionManager::write` 在持有全局 `sessions` Mutex 时对 PTY 做无超时 `write_all` + `flush`；CLI 不消费 stdin 时无限阻塞，拖住 snapshot/stop/start 与退出 | writer 移入每会话专用写线程（有界积压 + 5 s 超时 + 失败即标记关闭），全局锁只用于克隆写通道                                                     | `a_blocked_write_never_holds_the_session_table`：写入卡住时 snapshot/list_live/stop 均在 500 ms 内返回                                                                                |
| #88   | 前端把「单条大输入」当成「积压」，`inputBytes + bytes > 64 KiB` 直接 `fail()` 断连并丢弃粘贴内容                                                          | 输入按 UTF-8 码点边界切成 16 KiB 分块；上限改为 1 MiB 真实积压；超限只拒绝该次输入并经 `problem` 提示，连接保持可用；后端积压拒绝也按可恢复处理 | `delivers a large paste in bounded chunks instead of disconnecting`、`refuses only the overflowing input and keeps the connection`、`treats a backend backlog refusal as recoverable` |

本机结果：Rust 225 passed / 2 ignored，前端 145 passed（19 文件），`cargo clippy
--all-targets -- -D warnings`、TypeScript、ESLint 与 Prettier 通过。

边界：真机未构造"CLI 卡死不读 stdin"的现场，阻塞路径由 `GatedWriter` 模拟覆盖；
大段粘贴的行为由传输层单测覆盖，未在 GUI 中真实粘贴验证。

### rc.13 发布与实机复核

- PR #89 CI run `45588093298` 三端 pass；合并 `main@3bd6552`；打包 run `45588853733`
  四项成功。
- 发布 [v0.2.0-rc.13](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.13)
  Pre-release（未签名）。资产：setup 2,834,020 bytes / `87c842f9…`、desktop
  12,774,912 bytes / `e6bd462e…`、tui 481,792 bytes / `473ea887…`、tgz 4,089,049 bytes /
  `c93384db…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-3bd6552` 退出 0，注册与文件版本均为
  0.2.0-rc.13，安装后 EXE `18af6d30…`；检查更新显示“当前已是 0.2.0-rc.13”
  （证据 `E:\AgentTerm\runtime\rc13-acceptance`）。
- 两处真机缺口（已在 issue 关闭说明中标注）：未构造卡死不读 stdin 的 CLI，未在 GUI 中
  真实粘贴大段文本；对应行为由 `a_blocked_write_never_holds_the_session_table` 与
  三条传输层回归覆盖。
- #87、#88 已关闭并附修复说明；open issue 归零。

## v0.2.0-rc.12 复查补漏（2026-11-25）

用户追问"自查的问题用不用修"后重新核对，refine 结论：

| 项                                  | 我之前的结论   | 复核后                                                                                                                        | 处理                                                        |
| ----------------------------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `run_now` 未校验 `approval_pending` | 未列入问题     | **真缺陷**：`待确认`只在面板按钮拦截，IPC 可直接执行未确认任务                                                                | 后端加校验，新增 `a_pending_task_cannot_be_run_through_ipc` |
| `type Optional<T> = Option<T>` 别名 | "纯风格，不修" | 无正当理由，属我图省事                                                                                                        | 删除别名，改标准写法                                        |
| 退出时 10 s 取消不掉则阻止退出      | "设计取舍"     | 复核实际路径：取消约 10 ms 生效，进程树停止上限 2 s、读尾共 3 s，正常 < 6 s；仅运行线程自身卡死才会触发，此时阻止退出是安全侧 | 维持                                                        |

本机：Rust 224 passed / 2 ignored，Clippy `-D warnings` 通过。

### rc.12 发布与实机复核

- PR #86 CI run `45576130321` 三端 pass；合并 `main@b2dc6b2`；打包 run `45576835369`
  四项成功。
- 发布 [v0.2.0-rc.12](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.12)
  Pre-release（未签名）。资产：setup 2,825,112 bytes / `636557c7…`、desktop
  12,769,088 bytes / `36c0f6be…`、tui 481,792 bytes / `ad84b8df…`、tgz 4,084,766 bytes /
  `4c0fbdf3…`；GitHub 回读一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-b2dc6b2` 退出 0，注册与文件版本均为
  0.2.0-rc.12，安装后 EXE `800bc408…`；检查更新显示“当前已是 0.2.0-rc.12”。
- 待确认拦截双端一致：DOM 回归新增断言“待确认任务的『立即运行』按钮为 disabled”
  （`ScheduledTasks.dom.test.tsx`），后端由 `a_pending_task_cannot_be_run_through_ipc`
  覆盖；实机截图 `rc12-acceptance-03-pending.png` 显示“待确认”卡片。
- 真实任务存储已从 `backups/rc12-precheck-store.json` 还原（哈希 `692c596f…`）。

## v0.2.0-rc.11 交付自审复核（2026-11-25）

对 rc.10 做只读自审（主代理串行，不启用子代理）后，发现并修复 3 个真问题：

| 自审发现                                                         | 影响                                                    | 修复                                                                                                             | 回归                                                         |
| ---------------------------------------------------------------- | ------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| 解析成功但校验和不符的尾行也被当作“断电残行”丢弃                 | 可回退到上一版本，复活已删除的定时任务                  | 只有解析失败的尾行才视为残行；完整记录校验失败一律 fail-closed，原文件不动                                       | `a_valid_but_unverifiable_last_record_still_fails_closed`    |
| 认证限流按“令牌指纹”计数，换一个令牌就重新计数                   | 暴力猜测实际不再受限（安全性相对 rc.9 回退）            | 限流只作用于**拒绝**分支；正确令牌永远放行并清零该地址计数                                                       | `throttling_rejects_guesses_without_blocking_a_valid_token`  |
| 安装助手在临时目录写 `.ps1` 并用 PATH 里的 `powershell.exe` 执行 | 世界可写目录 + PATH 查找带来替换/劫持面，脚本也不会清理 | 改为 `-Command` 内联脚本、pid 与路径走环境变量，PowerShell 固定取 `%SystemRoot%\System32\WindowsPowerShell\v1.0` | 无新增自动化用例（需真实安装才能覆盖），在验收记录中标注未验 |

本机结果：Rust 223 passed / 2 ignored，前端 143 passed，`cargo clippy --all-targets
-- -D warnings` 与格式检查通过。

### rc.11 发布与实机复核

- PR #85 CI run `45573219294` 三端 pass；合并 `main@619b469`；打包 run `45573824979`
  四项成功。
- 发布 [v0.2.0-rc.11](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.11)
  Pre-release（未签名）。资产：setup 2,826,699 bytes / `a7aa9261…`、desktop
  12,761,088 bytes / `225e7d99…`、tui 481,792 bytes / `fd7ac2fd…`、tgz 4,077,627 bytes /
  `74c8cf5f…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-619b469` 退出 0，注册与文件版本均为
  0.2.0-rc.11，安装后 EXE `2bef2db0…`。
- 实机确认自审修复（证据 `E:\AgentTerm\runtime\rc11-acceptance`）：
  - 篡改夹具（第 2 条记录可解析但校验和伪造）：面板红字“定时任务存储校验失败”，
    存储文件 512 bytes **原样保留**、未产生 archive，未回退到 revision 1。
  - 残行夹具（第 2 条记录写到一半）：任务正常显示，文件重建为单条 374 bytes，
    损坏原件归档 451 bytes——自愈仍然有效。
  - 检查更新显示“当前已是 0.2.0-rc.11”。
- 边界：安装助手的新写法（内联 `-Command` + 固定 PowerShell 路径）需要一次真实升级
  才能端到端验证，本轮无更高版本可升，标注未验。

## v0.2.0-rc.10 缺陷收口（2026-11-25）

上一轮全面审核列出的问题，本轮逐项修复并补回归：

| 问题                           | 修复                                                                                                       | 回归                                                                                              |
| ------------------------------ | ---------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 更新安装与运行中的应用争抢文件 | `prepare_installer` 只下载校验；启动“等待本进程退出”的助手后再优雅退出                                     | `installer_digest_requires_the_currently_offered_update_url`                                      |
| 立即运行不可取消、面板锁死     | 运行改到后台线程，新增 `scheduled_task_running` / `cancel_scheduled_task`，面板 1.5 s 轮询并提供“停止运行” | `cancelling_reports_and_clears_the_running_task`、`offers a stop action while a run is in flight` |
| 退出时定时任务无收尾           | `Scheduler::shutdown` 取消并等待结果落盘，失败则阻止退出                                                   | `shutdown_returns_immediately_when_idle_and_times_out_while_busy`                                 |
| 创建后回报“计划时间”为现在     | 暂停草稿也计算真实下次时间，界面显示“启用后 …”                                                             | `a_paused_draft_reports_the_slot_it_would_run_at`                                                 |
| 断电残行导致永久校验失败       | 只丢弃尾部残行，归档原件后重建单条记录                                                                     | `a_torn_tail_is_dropped_and_the_store_repairs_itself`                                             |
| 崩溃后 Agy 配置残留            | 启动时清理旧的 `agentterm_scheduler` 条目                                                                  | 复用既有 Agy 合并/移除回归                                                                        |
| 认证限流可锁死其他会话         | 限流按 `ip + 令牌指纹` 计数                                                                                | `a_token_guess_lockout_does_not_block_another_session`                                            |
| 正常退出但留子进程被记失败     | 返回真实退出码并注明已清理子树                                                                             | 既有 `surviving_descendant_blocks_handoff` 仍覆盖中继路径                                         |
| 产物扩展名过窄                 | 扩到 CSV/TSV/日志/YAML/HTML/源码等文本格式                                                                 | `csv_and_source_artifacts_are_accepted`                                                           |

其他：`cargo clippy --all-targets -- -D warnings` 清零（含测试模块位置与冗余字段）；
构建生成的 `windows-schema.json` 加入 `.gitignore`；`docs/tasks.md` 的“通道选择”
改为与实现一致的“按当前版本自动选择”。

本机结果：Rust 222 passed / 2 ignored，前端 143 passed，Clippy 与格式检查通过。
代码签名仍是正式版阻断项，单独记录在 [发布签名](release-signing.md)。

### rc.10 打包与实机验收

- PR #84 CI run `45567875983` 三端 pass；合并 `main@ff96b2a`；打包 run `45568571445`
  四项成功（Windows/macOS 桌面与 TUI）。
- 发布 [v0.2.0-rc.10](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.10)
  Pre-release，标注未签名。资产：setup 2,824,677 bytes / `1377df9d…`、
  desktop 12,764,672 bytes / `f107cc20…`、tui 481,792 bytes / `e72e97b4…`、
  tgz 4,081,468 bytes / `a6fef32c…`；GitHub 回读摘要一致。
- 覆盖安装 `/S /UPDATE /D=E:\AgentTerm\app-ff96b2a` 退出 0，注册版本 0.2.0-rc.10，
  安装后 EXE `69feb072…`；`/UPDATE` 仍不重写快捷方式，已手动指向新目录。
- 实机确认（证据 `E:\AgentTerm\runtime\rc10-acceptance`）：
  - 启动正常，面板任务卡显示“启用后 11/26 15:36”（暂停）与“确认启用后按计划运行”（待确认）。
  - 日志尾部残行：写入 2 条有效记录 + 半条残行后启动，任务正常读出，文件被重建为单条
    记录（674 bytes），损坏原件归档为 `.archive-*`（793 bytes）。
  - 检查更新显示“当前已是 0.2.0-rc.10”。
  - 删除确认按钮可正常展开/取消，未误删任务。
- 边界：本轮未在实机点“立即运行”（会真实启动 CLI），该路径由
  `cancelling_reports_and_clears_the_running_task` 与 DOM 停止按钮回归覆盖。

## v0.2.0-rc.9 旧任务存储兼容与覆盖安装（2026-11-25）

- rc.8 实机打开定时任务面板时发现旧记录“存储校验失败”。原因是新增
  `approvalPending` 字段在反序列化后以默认值参与历史记录哈希，改变旧数据校验输入。
- 第一轮修复为值为 `false` 时跳过该字段序列化，并新增 rc.7 无字段记录回归；代码审查
  发现该写法会让 rc.8 自己写出的记录（始终带 `approvalPending:false`）校验失败，
  哈希比对实测 `e11fa2e3…`（rc.8 写入）与 `ea2fdd1b…`（rc.9 重算）不一致。
- 最终修复在读取时同时接受当前规范哈希与 rc.8 历史哈希，写入仍保持规范格式；PR #83，
  新增 rc.8 记录读取、更新后重新加载的两段回归。本机 `cargo test --lib scheduled_tasks`
  15 passed / 0 failed，`cargo fmt -- --check` 通过。
- 质量门：PR #83 run `45562842621` 三端 pass；合并 `main@11e74b5`。Windows 打包
  run `45563408130` 成功，TUI 沿用 run `45561377466`（该 crate 未改动）。
- 发布 [v0.2.0-rc.9](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.9)
  Pre-release，标签指向 `11e74b5`。资产摘要：
  `AgentTerm-0.2.0-rc.9-windows-x64-setup.exe` 2,826,878 bytes /
  `d92b2365e8cb6f1f603709561416a80280183963464701c20dfa96afd8851370`；
  `agentterm-0.2.0-rc.9-windows-x64.exe` 12,744,192 bytes /
  `e1808f4c3a5f670159b4876a4633bc52df64d653e5fea95b8b10943a3313b278`；
  `…-tui.exe` 481,792 bytes / `23e55a9f…`；`.tgz` 4,076,598 bytes / `5fb687d8…`。
  GitHub 回读 digest 与本地一致。
- 覆盖安装：安装器 `/S /UPDATE /D=E:\AgentTerm\app-11e74b5` 退出 0，注册版本
  `0.2.0-rc.9`，安装后 EXE 12,744,192 bytes / `9547223f…`；与 npm 包内 `vendor`
  副本仅 3 字节差异（偏移 9,638,136 起）。`/UPDATE` 不重写快捷方式，桌面与开始菜单
  已手动指向新目录。
- 实机验证（证据 `E:\AgentTerm\runtime\rc9-acceptance`）：
  - 真实旧存储 `%LOCALAPPDATA%\agentterm-scheduled-tasks.json`（8,877 bytes、4 个修订）
    正常读取，面板无错误，文件哈希 `692c596f…` 保持不变；该存储最终修订已删除任务，
    所以面板为空是真实状态。
  - rc.7 及更早格式夹具（无 `approvalPending`）显示任务卡与“1 小时 · Claude Code”。
  - rc.8 格式夹具（含 `approvalPending:false`）同样显示任务卡与“停用”状态。
  - 单实例：第二个进程退出 0，常驻进程仍为 1 个。
  - 检查更新：顶栏显示“当前已是 0.2.0-rc.9”。
- 边界：未验证到点后的真实 AI 执行；macOS 真机、签名和公证仍未验。测试夹具与原始
  存储备份在 `backups/rc9-legacy-store-2026-11-25`，验收结束后已还原真实存储。

## issues #71–#80 与 v0.2.0-rc.8（2026-11-25）

- 本候选绑定 `codex/issues-71-80`，Windows 本机已直接执行
  `pnpm check`，跨平台 Python 启动器和 `.cmd/.bat` shim 均通过。14 项质量门：
  前端 142 passed，Rust 213 passed / 2 ignored，TUI 15 passed，模板契约
  15 passed，lint、类型、构建、clippy 与格式通过。
- #71：due 任务先持久化推进结果再执行；新增 DST 不存在时刻、执行前持久化和
  待确认不自动运行回归。#72：压实增加 synced marker、候选/归档恢复，以及
  “崩溃后不得重开为空账本”回归。
- #73/#77：MCP URL 不再包含令牌，改用 Bearer 环境变量；令牌为操作系统
  CSPRNG，服务端加入整体 deadline、32 连接上限、失败限流、Host/Origin 校验、
  常量时间比较和写请求防重放。Agent 创建任务默认“待确认”，用户启用后才运行。
- #74：Windows、macOS、Linux 均执行完整项目质量门；GitHub Actions 固定到
  commit SHA，Rust 固定 1.90.0。#75：npm 打包冒烟生成 3,785,390 bytes
  tgz，确认含 `vendor/agentterm.exe`（11,758,592 bytes），该证据绑定当前
  rc.7 桌面 EXE 的打包脚本验证，不冒充 rc.8 最终资产。
- #76/#78：launcher 对账加入 mutation epoch；调度读取改为有界接收；Unix
  停止先杀进程组再移除；受控 relay 在退出时先停止；桌面加入单实例约束；
  Tauri 磁盘 I/O 命令转到 async 调度；受控派发运行时锁在中毒后恢复，并新增
  回归。
- #79/#80：新增 jsdom/Testing Library 交互回归；关闭确认、检查更新、定时任务
  确认/删除/刷新失败、文件搜索范围均有 DOM 覆盖。分隔条改为 pointer capture，
  支持方向键；窄窗侧栏使用 inert/visibility；任务卡不再随 revision 重挂载。
- 本节是合并前候选记录。GitHub CI、macOS/Linux 原生结果、rc.8 安装包和 Release
  摘要仍待后续补入，不能把本地 Windows 通过冒充其他平台。

## 定时任务入口收口与 v0.2.0-rc.7（2026-11-25）

- 顶栏“定时任务”由完整文字按钮改为 30px 时钟图标；保留
  `aria-label`、悬停提示、`aria-controls` 和展开态，面板内容与调度行为不变。
- App 定向回归 7 passed；Prettier、ESLint、TypeScript、治理校验和 Cargo
  lock 一致性通过。完整检查由 GitHub CI 执行。
- [PR #69](https://github.com/SophiaData/AgentTerm/pull/69) 的 CI
  `45528441685` 两端全绿后合入 `main`，合并提交
  `ccda90b4800f2b09410525199d9d9650a733d993`；合并后 main CI
  `45528745930` 在 Linux 与 Windows 两端通过。
- Windows 桌面与 TUI 打包运行
  [45529027876](https://github.com/SophiaData/AgentTerm/actions/runs/45529027876)
  成功。rc.7 安装器覆盖安装退出 0，实际安装
  `E:\AgentTerm\app-ccda90b\agentterm.exe`，EXE SHA-256 为
  `8736b15fd99729dfeefd9a8004f14433228e3f2b660b0d7494ea5a73b1263d7e`。
- 桌面和开始菜单快捷方式均已切换到新 EXE，测试时只保留一个 AgentTerm 进程。
  720×720 实机 UIA 中“定时任务”按钮为 `30×29`，点击后正常展开面板；
  证据为
  `E:\AgentTerm\runtime\acceptance-rc7-ccda90b\agentterm-rc7-compact-schedule.png`
  与同目录的 `agentterm-rc7-schedule-open.png`。
- 已发布
  [v0.2.0-rc.7 Pre-release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.7)，
  绑定提交 `ccda90b`，GitHub 回读 digest 与本地一致：

| 资产                                         |   bytes | SHA-256                                                            |
| -------------------------------------------- | ------: | ------------------------------------------------------------------ |
| `AgentTerm-0.2.0-rc.7-windows-x64-setup.exe` | 2685357 | `2edcc6f64bfb1e6acad3e393455fd0b9537fbbce937b1599730c249c0278d4ca` |
| `agentterm-0.2.0-rc.7-windows-x64.exe`       |  455680 | `d5148f55182c842521f733e941d5d00877fb0f89b061878f68d2b65a81659081` |
| `agentterm-0.2.0-rc.7.tgz`                   |  237436 | `3299e8a19bdff48154fb82b6ba7391e7bb2f6907816969510b82b9b8f16f2503` |

- rc.7 客户端实际检查更新后显示“当前已是 0.2.0-rc.7”。本轮仍是主 Agent
  串行自验收，不冒充用户验收或独立评审。

## issues #55–#66 与 v0.2.0-rc.6（2026-11-25）

- 本轮按仓库 `project-policy.json` 逐项执行质量门。Windows 环境没有 `python3`
  命令别名，因此 `pnpm check` 包装器在命令解析处退出；随后用 `python`
  执行同一份 13 项检查，未跳过检查项。完整 Git Bash/Linux 原命令由 GitHub CI
  再执行一次。
- 前端：135 passed；Prettier、ESLint、TypeScript、Vite 生产构建通过。
- Rust：203 passed / 2 ignored；`cargo fmt --check` 与
  `cargo clippy -- -D warnings` 通过。新增覆盖包括超过 1 MiB 的输出排空、
  进程树超时、调度 tick、并发运行拒绝、四套存储归档压实、文档锁短竞争重试、
  会话列表对账、更新器 SemVer/资产/digest 分支。
- TUI：15 passed；格式与 clippy 通过，release 构建通过。
- 模板契约：13 passed；治理检查确认 15 个必需文件存在。
- PR [#67](https://github.com/SophiaData/AgentTerm/pull/67) 的 CI
  `45452101582` 全绿后合入 `main`，合并提交为
  `524f23e6196447c17bee5d2cfa9f10bb87b4647e`；合并后的 main CI
  [45452732328](https://github.com/SophiaData/AgentTerm/actions/runs/45452732328)
  在 Linux 与 Windows 两端均通过。GitHub 当前 open issue 为 0。
- Windows 包构建
  [45453294628](https://github.com/SophiaData/AgentTerm/actions/runs/45453294628)
  成功。rc.6 安装器已覆盖安装到 `E:\AgentTerm\app-25ca6dd`，退出码为 0；
  桌面与开始菜单快捷方式均指向该 EXE，测试时只保留一个 AgentTerm 进程。
  UI Automation 确认窗口响应正常，实际安装 EXE 的 SHA-256 为
  `c723e94ff1173bbb390fc086a27784c46f092425cf7bc885b27938224f2feb58`。
- 已在
  [v0.2.0-rc.6 Pre-release](https://github.com/SophiaData/AgentTerm/releases/tag/v0.2.0-rc.6)
  发布 Windows 安装器、Windows TUI、npm tgz 和 `SHA256SUMS.txt`。Release
  绑定合并提交 `524f23e`，GitHub 回读 digest 与本地一致：

| 资产                                         |   bytes | SHA-256                                                            |
| -------------------------------------------- | ------: | ------------------------------------------------------------------ |
| `AgentTerm-0.2.0-rc.6-windows-x64-setup.exe` | 2685345 | `82025ed495b9a0305c0d06ce215e92b0bc8b690693b7f7ed49b43ebb9e742a0a` |
| `agentterm-0.2.0-rc.6-windows-x64.exe`       |  455680 | `91589ac0864364ab9ef08657713d885ed314f66a3149e55eb0563a1df433ceb1` |
| `agentterm-0.2.0-rc.6.tgz`                   |  237388 | `498749422f096685e33a10a5683e92f74c65d7e8c4e0adbfc3602219caf3581a` |

- 720×720 原生窗口完成 UIA 与截图验收：侧栏从窗口外展开时显示完整项目、
  CLI 状态和新建会话入口；收起后文件抽屉占 493px，可展开 `source`、搜索、
  打开 `README.md` 并显示 `2975 字节 · 只读` 的中文纯文本预览。证据在
  `E:\AgentTerm\runtime\acceptance-rc6-524f23e\agentterm-rc6-720-sidebar.png`
  与 `agentterm-rc6-720-files.png`、`agentterm-rc6-720-readme.png`。
- 真实启动 Claude Code `2.1.336` 后，会话显示“运行中”，终端中英文与路径显示
  正常；运行中标签的关闭按钮弹出二次确认。验证“继续使用”后标签保留，再确认
  结束后标签、运行中状态和对应 CLI 进程均消失，没有残留会话。定时任务面板
  实机显示 Agent 创建入口、空状态和管理边界。
- 点击“检查更新”后，rc.6 客户端读取已发布 Release 并显示
  “当前已是 0.2.0-rc.6”。本机验收由主 Agent 串行执行，不冒充用户验收；
  macOS 真机、真实用户工作流和实际等待到点后的 AI 定时执行仍单列观察。

## Agent 原生定时任务与 rc.5（2026-11-24）

- 交互改造由 PR #52 交付并合入 `main`，合并提交 `25ca6dd362e0c14797b471a067584e5a4fc7db30`。CI `45386670629` 的 Linux `quality` 与 Windows `windows-frontend` 均通过；Windows Rust 测试启动时的 `STATUS_ENTRYPOINT_NOT_FOUND` 通过给测试链接目标嵌入 Common Controls v6 manifest 修复，未跳过测试。
- PR #52 使用 Windows 构建 `45387134963` 生成 rc.4；同目录替换后继续发现 Agy 报错 `unknown setting "mcpServers"`。因此没有把“会话能启动”当成 Agy 集成通过，转由 PR #53 修复。
- PR #53 将 Agy 改为使用其标准 `~/.gemini/config/mcp_config.json`，只在会话期间合并 `agentterm_scheduler`，退出时只移除自己的条目。CI `45389835964` 两端通过；Windows 构建 `45390261144` 成功并生成 rc.5。
- 本机完整 Rust 回归：183 passed / 2 ignored，`cargo clippy --lib -- -D warnings` 通过；前端 123 passed，TypeScript、Prettier、模板治理通过。新增 Agy 配置回归验证保留其他 MCP，并验证清理只删除 AgentTerm 条目。
- rc.5 安装器 SHA-256 为 `71c8b289f90c533af1ca3ff635fe6789a8047b2941056d8ce9da09c1be297063`。安装器退出 0，覆盖同一目录 `E:\AgentTerm\app-25ca6dd`；实际 EXE 为 11464704 bytes，SHA-256 `04af13a322425d12bee324c718172c13d545b029ef47cfeb15588f7d03a3c29b`。桌面与开始菜单快捷方式都指向该目录，测试时只存在一个 AgentTerm 进程。
- Windows UI Automation 实际启动 Agy 1.5.15，会话显示“运行中”；其配置指向本机 `agentterm-scheduler`，MCP initialize 返回协议 `2024-11-05`，工具列表为 `schedule_task,list_scheduled_tasks`。确认结束 Agy 后，进程退出且 `mcp_config.json` 中 AgentTerm 条目被移除。
- 定时任务面板实机显示紧凑任务卡，运行结果折叠，底部只显示“创建入口在会话里”的说明，不再有自然语言输入框或手工表单。旧版曾经误建的“每 1 小时”任务仍保留，需用户在新面板中删除后重新通过 Agent 创建。
- 真实交互由主 Agent 串行自检；不宣称独立评审或用户验收。macOS 真机、真实模型发出工具调用和长期定时触发仍需单独验收。

## 项目文件浏览切片（2026-11-23）

- 用户明确要求解决 CLI 查看文件不方便的问题。本切片增加当前项目文件面板：目录展开/收起、刷新、点击只读预览、关闭预览及打开系统资源管理器。面板跟随当前项目，与任务记录互斥，现有终端保持挂载；窄窗以抽屉展示。
- 后端只接受已登记项目 ID 与相对路径；覆盖目录穿越/绝对路径/替代数据流拒绝、普通文件检查、链接目录拒绝、中文/BOM 文本读取、1 MiB 预览限制和 1000 项目录限制。新增 Rust 回归尚待本 PR 的 GitHub CI 执行；不把静态检查写成后端运行通过。
- 本地只运行相关四个前端测试文件，31 passed；包括旧文件迟到回包不覆盖新选择、关闭预览后迟到错误不显示、项目间状态隔离、刷新获得 CLI 更新、读取失败重试，以及文件中的 HTML/script 以纯文本呈现。TypeScript 与改动范围 ESLint、格式检查通过。
- 原地址修复的 CI `45207152043` 在本次需求追加后主动取消，不计通过。文件浏览与地址修复共用正式 [PR #36](https://github.com/SophiaData/AgentTerm/pull/36)，完整检查、合并、安装包和原生核验结果以该 PR 正文与 Checks 为准。下方 `52a9a59` 是此前已安装版本，不含本次两项界面增量。
- 本节是提交前验证记录。文件编辑、删除、重命名、自动目录监听、非文本内嵌预览不在本切片内；大文件/非文本文件使用系统资源管理器入口。Agy 真实对话和完整停止恢复仍单列，#12/M4 不因此完成。

## 首页地址前缀修复（2026-11-23）

- 用户反馈首页地址“乱码”。定向回读首页首个项目，实际存储路径为 `\\?\E:\AgentTerm` 且目录存在；`projects.rs::normalize_project_dir` 使用 Windows `canonicalize`，首页原先直接显示该内部长路径前缀。此处是路径呈现问题，未发现这条地址的字符编码损坏。
- 前端 `displayPath` 仅将明确的 `\\?\盘符:\` 与 `\\?\UNC\服务器\共享` 转为普通地址，在首页地址、项目设置、项目/会话提示与最近会话提示使用。其他路径保持原样；后端、项目 ID、持久化、路径比较与启动参数继续使用原路径，没有迁移或改写项目记录。
- 本地定向回归先在旧实现得到 2 failed（盘符及 UNC 的首页地址），修复后 `pnpm exec vitest run src/App.test.tsx src/projects/displayPath.test.ts --maxWorkers=1 --no-file-parallelism` 为 20 passed；包含中文和空格、网络共享、普通 Windows/macOS 路径、未知设备路径不误改，以及最近会话提示。仅运行必要的前端回归，完整质量检查和打包继续在 GitHub 串行进行。
- 本节记录修复提交前的复现和验证。下方 `52a9a59` 安装证据来自修复前的包，不包含本次地址显示修复；本修复 PR 的最新检查、合并与打包结果以其 Checks / 正文为准。Agy 真实对话、完整停止恢复及 #12/M4 仍独立验收。

## Windows 安装与启动核验（2026-11-23）

- 用户明确要求“安装一下吧”，并要求确认无问题的改动提交合并，不长期留在草稿。按本次授权下载构建 `45169830049` 的 `windows-x64-nsis` 附件，实际归档 SHA-256 与 GitHub 返回的 `14c79752a1c291d90a6ca16718fdad1ad1388df1ca20797c0b21208537998bda` 一致；来源为已通过 CI 的 `main` 提交 `52a9a59585a9746327d83127fe29369d70ddcf2b`。
- 安装器 `AgentTerm_0.2.0-rc.1_x64-setup.exe` 为 2462406 bytes，SHA-256 `35b82d150f21b93005fd75efc6c6ebbf512dd9bd505bf7d477879b1d136c3e1e`。核对 Tauri CLI `2.12.5` 的 NSIS 模板后，以 `/S /UPDATE /D=E:\AgentTerm\app-52a9a59` 安装到新目录；`/UPDATE` 跳过旧版卸载，安装器 PID 31408 退出码为 0。
- 实际安装 `E:\AgentTerm\app-52a9a59\agentterm.exe` 为 10791424 bytes，SHA-256 `262e03f4fadd4e8a16c963cb35f5303400cb41544560da58747879f6292f99cf`；卸载注册信息的安装位置已指向新目录，版本仍为 `0.2.0-rc.1`，辨别本轮构建须同时核对提交和摘要。
- 安装前已在 `backups/install-52a9a59-2026-11-23` 备份旧可执行文件、卸载程序、安装信息和快捷方式。旧目录 `E:\AgentTerm\app-a7c59bf` 的两个程序文件安装前后摘要一致；桌面与开始菜单的 `AgentTerm.lnk` 均已指向新 EXE，工作目录为新安装目录。
- 新版进程 PID 23224，实测可执行路径为新目录，窗口标题 `AgentTerm`、窗口句柄非零、`Responding=True`。该证据仅证明安装和窗口启动，不代表 Agy 会话、中文交互、停止恢复或 #12/M4 完整验收通过；没有创建正式 Release。
- 本轮直接执行授权的附件下载与 NSIS 安装均成功；没有使用此前被拒绝的临时 MSI 解包方案。下方“尚未下载/安装/启动”属于旧轮记录。唯一下一项仍为在模型可用后，对本次固定包验收 Agy 真实交互及执行→停止→重启核实→换绑接续。

## PR #35 合并与 main 安装包（2026-11-23）

- 用户明确授权“测试通过就合并打包”。PR 最终提交 `7cd670a8f73da2f988b76801410829dfecb14daa` 的 [CI 45165330066](https://github.com/SophiaData/AgentTerm/actions/runs/45165330066) Linux/Windows 两端成功后，[PR #35](https://github.com/SophiaData/AgentTerm/pull/35) 已合入 `main`，合并提交 `52a9a59585a9746327d83127fe29369d70ddcf2b`；合并后的文件内容与已验证 PR 相同。
- 合并后的 [CI 45167546361](https://github.com/SophiaData/AgentTerm/actions/runs/45167546361) 两端成功：Linux 13 项质量检查通过，后端 169 passed / 2 ignored、TUI 17 passed；Windows 后端 164 passed / 2 ignored，两项 Agy 默认目录及 PATH 优先级回归均通过。全部在 GitHub 串行完成，本地未重复编译。
- 等 `main` CI 完成后，才启动 [Windows 构建 45169830049](https://github.com/SophiaData/AgentTerm/actions/runs/45169830049)，同一合并提交的 Windows x64 NSIS 安装包构建成功，用时 11 分 41 秒；本次未构建独立 TUI 包。
- 附件 [windows-x64-nsis](https://github.com/SophiaData/AgentTerm/actions/runs/45169830049)，2462588 bytes，GitHub 附件 SHA-256 `14c79752a1c291d90a6ca16718fdad1ad1388df1ca20797c0b21208537998bda`，回读时未过期，保留至 2027-02-21。此摘要属于 GitHub 附件，不代表解包后的安装器或应用 EXE。
- 本轮仅完成合并与构建，没有下载、安装或启动新包，没有创建正式 Release；此前下载/临时 MSI 解包的自动审批阻塞未重试或绕过，模型代理本轮未重新探测。Agy 应用内检测、中文交互及真实停止恢复仍待验收，#12/M4 不因此标记完成。下一项为使用此 `main` 包完成原生验收。
- 以下是各轮历史证据；旧的“草稿/不合并”和旧包链接不代表最新交付状态。本段记录合并及打包时的状态，后续安装结果见上一节；构建状态与下载入口同时记录在 PR #35 正文。

## Agy 默认安装目录检测补修（2026-11-23）

- 用户要求继续适配 Agy；本机 `Get-Command agy` 未找到入口，但定向检查 `%LOCALAPPDATA%\agy\bin\agy.exe` 后，真实 `--version` 返回 `1.5.15`，`--help` 正常退出。该目录不在当前 PATH 中，原 `candidate_search_dirs` 又仅补查 npm/pnpm 等目录，因此漏检；不能据 PATH 缺失断言 Agy 未安装。
- 安装目录依据为 [Antigravity 官方排障说明](https://antigravity.google/docs/cli/troubleshooting/) 与本机实际路径。Windows 搜索现在追加该默认目录，仍优先使用用户已有 PATH；检测和手动终端启动共用此搜索入口。未修改全局 PATH、账号、模型或 Agy 设置。
- 新增 Windows 回归：无 PATH 条目时从默认目录识别版本（含路径空格、目录缺失）；显式 PATH 安装优先于默认安装。测试使用临时 `.cmd` 夹具，不冒充真实 Agy 对话。完整质量检查和打包走 GitHub 串行，本地不重新构建 Tauri。
- 代码 `a7f48874da5103acfb42294412f49516753a0cde` 的 [CI 45159685193](https://github.com/SophiaData/AgentTerm/actions/runs/45159685193) 已全部成功：Linux 13 项质量门通过，后端 169/2 ignored、TUI 17；Windows 后端 164/2 ignored，新增两项 Agy 回归均通过。单个 DeepSeek 串行静态评审 PASS；改动文件格式、字节与 diff 检查通过。
- 同一代码的 [Windows 包 45163296814](https://github.com/SophiaData/AgentTerm/actions/runs/45163296814) 已构建成功。附件 `windows-x64-nsis`，2461314 bytes，GitHub 附件 SHA-256 `0afce80495e73470c9813a85c36de894c073b70a71044cf6f16076ef50e60a39`；摘要不代表安装器或应用 EXE。先完成 CI，再评审、打包；无本地完整编译，未创建正式 Release。
- 尚未验证：新包内 Agy 检测与交互终端、中文输入/回复、快捷键、退出及历史重开。真实 CLI `--version/--help` 仅证明入口可执行，不等于完整终端验收。任务抽屉受控派发仍只开放 Claude，未为 Agy/Codex 新增自动派发或原生 resume。收尾回读 `127.0.0.1:15721` 仍无监听；此前下载/临时 MSI 解包命令被自动审批以 `blocked by policy` 拒绝且未给细因，未重试或绕过，新包未安装运行。
- 非阻塞评审建议：后续加强生产目录拼装入口的回归；当前测试直接调用默认目录辅助函数并手工拼接 PATH 顺序，生产调用关系已静态核对。本轮不为建议项扩大改动。

## #12 串行评审补修（2026-11-23）

- 历史记录（已由当前规则取代）：该轮曾使用单个 DeepSeek 子代理做只读评审。
  当前项目按用户 2026-11-20 的明确要求禁止开发/评审子代理，统一执行
  主 Agent 串行自检；仓库内 `.claude/agents/qa-reviewer.md` 已改为禁用的
  只读遗留说明。当时首轮静态结论 FAIL：非 Linux Unix 错用 `/proc` 缺失判
  退出；停止与后续阶段写入竞争可能把任务留在同一 owner 的 `pausing`。
- 停止竞态回归先在旧实现实测失败：`stop_racing_with_handoff_or_final_report_keeps_task_recoverable`，实际 `Pausing`、预期 `RecoveryRequired`，0 passed / 1 failed；修复后执行转验收和最后报告两个竞争窗口均通过。
- 修复：Unix 只在 `kill(pid, 0)` 明确返回 ESRCH 时证明退出；`/proc` 仅用于 Linux 身份核对。macOS 活进程身份暂归 `Unknown`，继续阻断恢复。后台异常后有界读取当前版本并推进待核实，仅允许本次派发的版本；持久化仍失败时，空闲后台加执行阶段显示只读核实入口，人工接回再次验证全部旧进程已退出，并持有运行锁防止同时新派发。
- Windows 本地 `pnpm check` 13 项全部通过：前端 89、Rust 后端 162 passed / 2 ignored、TUI 15、模板契约 13；单 worker、单 Rust job。新增 5 项回归覆盖停止竞争、迟到失败不覆盖新尝试/owner、后台结束后同 owner 接回、身份未知继续占用、活进程无启动身份不得判退出。另有 Unix 非法 PID 断言，须由 Unix CI 执行。跨平台旧夹具已改用实测退出的子进程 PID，不以 `u32::MAX` 假定退出。
- 本轮全量检查保留既有 `sessions.rs` 测试未使用 Result 和 TUI `serde` 未使用依赖警告；未据此扩大改动。临时 Python/pnpm 原生入口只作用于检查进程 PATH，构建和测试缓存位于 E 盘。
- 第二轮单个 DeepSeek 只读复审 PASS（仅静态）；15 个交付文件字节检查通过。代码提交 `c322c4ab1b3f08d386a07f1a9dabb3257f411247` 已推送 PR #35。[GitHub 质量检查 45149490139](https://github.com/SophiaData/AgentTerm/actions/runs/45149490139) 两 job 均成功，Linux 后端 169/2 ignored、TUI 17，Windows 后端 162/2 ignored。最后跨平台夹具调整后的定向测试亦通过；Windows 结果不替代 macOS 真机。
- [Windows 包 45151496125](https://github.com/SophiaData/AgentTerm/actions/runs/45151496125) 成功，绑定 `c322c4a`。附件 `windows-x64-nsis`，2471787 bytes，GitHub 附件摘要 `sha256:3233abf9f36f40237b11a644aa9f5630b07a205329791c8cc1225f4e97067c67`；不是解包后 EXE 摘要。提前触发的 45149507161 因与延迟出现的 CI 短暂重叠而主动取消，不计通过；最终构建在 CI 全部成功后才触发。11 月 21 日旧包不含本轮增量。
- 11 月 23 日环境回读：PR #35 仍为未合并草稿。`127.0.0.1:15721` 无监听，24-byte 账本 SHA-256 仍为 `70871f764d93687bb184524eea2cd1651610d49eb544a35e22cff2d8f8509be0`。收尾时旧 PID19268 已不在，39860 的路径/创建时间未变；本轮未操作旧应用，退出原因未查。此前自动审批拒绝未解除，未重试下载/解包，新包未安装或启动；原生验收仍为 0 项通过，#12/M4 保持未完成。
- 本轮测试程序、生成 schema、E 盘编译与测试目录已移入回收站，备份保留；回收不计物理空间释放。用户纠正后，后续完整测试/打包优先在 GitHub 串行执行，本地只做必要最小复现，避免重复编译及堆积缓存。
- 首轮建议项留待原生验收：短暂轮询错误成功后仍需手动刷新；会话换绑在持锁前检查状态，存在刚结束会话被绑定的窗口，派发前仍会重新校验。未将建议项扩入本次修复。

## #12 停止与重启接续修复（2026-11-21，本轮）

基线 `30c4204` 的 CI `44893208852` 已通过。本轮在 `codex/recovery-acceptance` 上顺序实施与主 Agent 自检，不调用开发或评审子 Agent。以下记录属于本轮；下方历史切片不代表当前整体验收。

- 复现：新增 `restart_during_running_exposes_recovery_without_rewriting_the_ledger` 在修复前失败，原因是旧 owner 的 `Running` 任务未返回恢复评估（0 passed / 1 failed，exit 101）。修复后通过。
- 本地 Windows：`pnpm check` 的 13 项全部通过；前端 89 passed，Rust 后端 157 passed / 2 ignored，TUI 15 passed，模板契约 13 passed。两个 ignored 是现有由父测试调用的子进程入口。全部串行、单 worker / 单 Rust job。
- 新覆盖：执行/验收/暂停/等待阶段崩溃后接回、读评估不改账本、活协调进程阻止接管、旧票据拒绝、会话历史持久化与换绑冲突、UI 恢复换绑入口、已持久化用户停止原因不被后台替换。
- 本机 `python3` 与 Python 子进程对 `pnpm` 的解析缺失，通过本轮临时原生命令入口调用既有 Python/Node 解决，不更改全局配置。首轮格式错误核实为 Git CRLF 检出转换，恢复与 HEAD 完全相同的 LF 字节后原格式门通过，无全项目格式内容改动。
- 固定代码版本：`3c7824baebe71e0026f1680fc700ff5fafb0e5ab`，草稿 [PR #35](https://github.com/SophiaData/AgentTerm/pull/35)，[质量检查 44897184829](https://github.com/SophiaData/AgentTerm/actions/runs/44897184829)；运行结果以该链接回读为准。本段后续仅更新证据，不更改包内代码。
- [Windows-only 打包 44897226917](https://github.com/SophiaData/AgentTerm/actions/runs/44897226917) 已成功，绑定上述代码提交。附件 `windows-x64-nsis`，ID `14704842120`，2470415 bytes，GitHub 附件摘要 `sha256:1dbaa9ca8d7db155facda414cba6b995fb9b54ded35e828fe433450212afd959`；这是附件摘要，不冒充解包后 EXE 摘要。未创建正式 Release。
- 原生验收 BLOCKED / 0 项通过：下载构建附件并启动临时 MSI 解包工具的整组命令被自动审批拒绝，返回 `blocked by policy`，没有更具体原因；拒绝发生于执行前，目标下载目录与 MSI 文件均不存在。没有换工具或拆命令重试。另对 `127.0.0.1:15721` 做 TCP 探针，当前无监听且连接失败，真实模型回复无法验证。
- 未安装或启动新包；旧应用 PID 19268、39860 的路径和创建时间保持不变。空账本仍为 24 bytes，SHA-256 `70871f764d93687bb184524eea2cd1651610d49eb544a35e22cff2d8f8509be0`，与测试前备份相同。没有创建业务任务、修改全局模型配置或使用全局键盘鼠标注入。真实执行/停止/重启/接续、审批、物理输入均不能以本地或 CI 测试代替。
- 尚未交付：#13 证据失效与完成释放、外部作业撤销、CLI 原生对话 resume、macOS 真机验收。#12 与 M4 暂不关闭。

## 验收现状与下一项（2026-11-20）

当前双终端分屏代码6a0615d4d44ac0e165109324112a176bd7edd44a通过串行CI44747204310：两端前端75、Linux Rust123、Windows Rust114、TUI17，13项质量门通过。新增14项前端回归；最初b14322f8候选CI44746013910因补正跨项目焦点同步而主动取消，不计作失败或通过。分屏覆盖：显示与输入焦点分离、拖动/键盘调比例、窄空间上下布局、双侧独立尺寸同步、单屏/新建页保持挂载。新增回归检查替换当前格、关闭另一格、失败保留、自然退出和只剩一个会话；原生验收使用离线PTY测试程序，UI Automation只定向调用控件；不使用系统键盘/鼠标注入。Windows-only打包44749553746成功，artifact14635751234；已安装并用真实Claude Code 2.1.326补验启动与会话管理，详见下节。测试结果绑定本轮提交，不沿用下方多会话结果冒充。

### 会话历史与再次打开切片（2026-11-21，本地自动测试、CI与原生验收通过）

- 本地验证覆盖 Rust 128 passed / 2 ignored（含 `session_history` 9 项：配置校验、起止跨实例重载、重复/缺失拒绝、50 条窗口裁剪、尾行损坏/无换行截断/摘要篡改失败关闭、锁冲突、非法时间戳拒收，以及 `sessions` 4 项：未配置拒查、单次配置、显式停止记 `已停止`、退出清理记 `应用退出`），前端 Vitest 82 passed（新增 10 项覆盖 `sessionHistory` 辅助函数与首页 `最近会话` 渲染/错误重读/缺失工具禁用），`eslint`、`tsc --noEmit`、`prettier --check`、`vite build`、TUI 15 passed、模板治理 13 项全部通过。
- 本机工具链限制：Windows 未安装 `rustfmt`/`clippy` 组件，这两项静态门禁由 Ubuntu CI 执行并通过；Windows 安装包已完成桌面重启后真实“再次打开”验收，详见下方 Codex 原生桌面验收段。
- 前序真实 Claude Code 2.1.326 补验补充（绑定已安装 6a0615d4 包 / PR #30 `2779327b` CI44757159573 成功）：定向 `WM_CHAR` 输入中文、数字 `1234567890` 与标点均完整回显，切标签未提交内容保留，退格与 `/help` 自动补全有效；合成 Enter/CR 未触发提交且会话 JSONL 无新记录，提交、方向键定位、物理键盘/IME、审批与分隔线拖动仍为 NOT RUN。

### Windows Codex 解析与乱码修复（2026-11-21，本地单测、CI与真机通过）

- 本地验证：`cargo test -- --test-threads=1` 132 passed / 2 ignored（新增 `tools::tests::windows_skips_extensionless_and_ps1_shims_and_prefers_exe_over_cmd`、`sessions::tests::trim_buffer_front_avoids_splitting_ansi_escape_sequences`、`sessions::tests::spawn_pty_strips_verbatim_paths_and_sets_utf8_env`、`sessions::tests::build_pty_command_wraps_windows_cmd_and_strips_verbatim_cwd`）；前端 Vitest 83 passed（新增 `offsetStitch` UTF-8 continuation bytes 对齐测试），`eslint`、`tsc --noEmit`、`vite build`、TUI 15 passed、模板治理 13 项通过。
- 过程教训与限制：在无控制台句柄（`GetConsoleWindow()==0`）测试进程中直接从单元测试启动真实 ConPTY `cmd.exe /D /C` 会挂起或异常退出（`0xFFFFFFFF`/`0xC000013A`），因此将命令构建与路径/UTF-8 规则抽为纯函数单元覆盖；真机桌面窗口下的 Codex 启动、中文无乱码渲染与重启后再次打开已由下方独立验收补足。

### Windows Codex 原生桌面验收（2026-11-21，已通过）

- 新包 `E:\AgentTerm\app-a7c59bf\agentterm.exe` 与旧版 `E:\AgentTerm\app\agentterm.exe` 并行运行；旧版 `PID 19268` 及其中 3 个 Claude 会话未关闭或接管，新版使用独立 `PID 23264`/重启后 `PID 39860`。
- 新版真实识别并启动 Codex `v0.169.0`；定向窗口消息输入 `请只回复：中文测试通过` 后，终端完整显示中文输入与 Codex 回复 `中文测试通过`，截图证据为 `.trash/2026-11-19/agentterm-split-codex-chinese.png` 与 `.trash/2026-11-19/agentterm-split-codex-response.png`。
- 结束新版 Codex 会话并重启新版应用后，首页重新读取持久化历史，显示原项目/工具的最近会话；点击“再次打开”成功新建 Codex 终端并显示运行态。该功能是新开进程，不是 CLI 原生 `resume` 或旧实例接管。
- 分屏补验：两个真实 Codex 会话可进入双终端布局；分隔线竖向状态支持定向 UIA 焦点与 `Right` 微调，`Home`/`End` 设置边界、`Enter` 复位均生效；窗口缩窄至 900px 后自动切换为横向上下布局，分隔控件尺寸由约 `8×625` 变为 `668×8`。本轮未验证真实物理键盘/IME、`Shift+Tab` 审批快捷键与物理鼠标拖动；定向 UIA/WM_CHAR 验证未使用全局键盘鼠标注入。

### #12 启动身份、停止请求与停止证据基础切片（2026-11-21）

- Rust 单线程测试：146 passed、2 ignored、0 failed；新增账本显式接续、活进程阻断、接续后新 dispatch 隔离旧回报测试，覆盖停止请求幂等、启动事件先落盘、进程身份回写、停止请求先写启动事件、终止事件为 `Unknown`、确认停止证据、`RecoveryRequired` 占用保留，以及启动边界未知/身份匹配/身份不匹配/进程已退出分类。`cargo check --manifest-path src-tauri/Cargo.toml` 通过。
- 实现边界：启动事件先写入，子进程加入隔离范围后记录 PID、可执行文件和平台可用的启动 token；停止请求先持久化，再停止进程；停止确认失败不释放占用。重启核实只读，`Exited` 仍需人工确认后才能显式接续；`Alive`/`Reused`/`Unknown` 继续阻断。接续迁移到新 owner 和新 revision，旧回报不能通过新 dispatch 校验。正常退出保存已确认停止证据；超时、异常、残留、结果未知或停止不确定保持占用并待核实。
- 当前仍未实现前端停止/接续命令、前端受管派发、外部作业撤销、真实CLI权限验收和用户验收；因此 #12 与 M4 均未完成。下一项是把接续入口接到受控人工核实界面，并继续覆盖多旧尝试、迟到回报持久记录和跨重启竞态。

### #12 功能侧恢复核实界面（2026-11-21）

- 后端 `workbench_snapshot` 在 `RecoveryRequired` 任务下返回每个未结束尝试的只读进程观察结果；新增 `resume_main_task_after_recovery`，在命令内重新检查 task ID、generation、revision、计划归属及所有旧尝试是否均已 `Exited`，通过后才执行账本 CAS 到 `RecoveredReserved`。命令不启动 CLI，也不释放任务占用。
- 前端任务抽屉展示尝试编号、步骤和观察结果；活跃、PID复用、启动身份缺失或未知状态只显示“重新核对”，全部退出后才显示“核实并接回任务”。前端回归 15 passed；Rust command 定向测试 13 passed；前端 `tsc --noEmit`、Rust `cargo check` 和 `git diff --check` 通过。
- 该阶段当时的全量结果为 Rust 148 passed / 2 ignored、前端 Vitest 84 passed；随后已继续完成会话关联切片，当前结果见下方。Windows 未安装 `rustfmt`，项目固定的 `pnpm check` 仍被 `python3` 命令缺失阻塞；本阶段没有把功能标为完成。

### #12 真实 CLI 会话与任务记录显式关联（2026-11-21）

- 新增任务文档 `sessionLink` 和 `associate_task_session` command。关联前后端核对 session ID 对应的 PTY 仍在运行、任务与会话项目路径一致、task ID/generation/revision 未变化；绑定只允许从无到有，同值重复操作不追加记录，其他会话换绑被拒绝。
- 前端任务抽屉在当前任务存在且当前会话仍运行、项目一致时显示“关联当前会话”；跨项目、已退出或已有其他绑定时不显示。绑定后回读显示工具和 session ID，任务记录与会话关系可追溯。
- 本地验证：前端全量 Vitest 85 passed，Rust 单线程 150 passed / 2 ignored，`pnpm build`、`tsc --noEmit`、本轮文件 Prettier、`cargo check` 和 `git diff --check` 通过。未做真实桌面点击验收、未启动真实 Agent 任务、未接受控派发；本轮仍不把 #12 标为完成。
- 质量检查：`pnpm lint`、`pnpm typecheck`、`pnpm test`（83 passed）和 `pnpm build` 通过；`pnpm check` 及 `python scripts/run_quality.py` 被项目固定的 `python3` 命令阻塞。`pnpm format:check` 仍报告仓库既有 48 个文件格式不符；Windows 未安装 `rustfmt`/`clippy` 组件，本轮未将其失败改写为通过。

### #12 受控派发最小入口（2026-11-21）

- 后端新增 `dispatch_controlled_task`：只接受已有计划、当前账本的 `taskId/generation/revision`、已关联且仍运行的同项目会话；绑定信息、工具类型和计划归属由 Rust 从后端状态重新读取，前端不能自填路径、工具或授权。
- 当前仅允许 Claude Code 适配器。relay 固定使用 `--tools ""`、空 MCP 配置、禁止 MCP 工具和无外部操作提示；执行 Agent 与验收 Agent 顺序运行，当前手动终端保持独立，结果写回任务事件。
- 前端任务抽屉在条件满足时显示“开始受控执行”，Codex/Agy、跨项目、未绑定、会话结束、待核实、非预留阶段和过期 revision 均不显示或被后端拒绝。重复点击由前端单请求锁和后端阶段/revision 校验共同阻止。
- 本轮定向验证：任务页 17 passed；Rust `task_commands` 15 passed；`pnpm typecheck` 和 `cargo check --manifest-path src-tauri/Cargo.toml` 通过。全量测试、构建、格式检查和单线程 Rust 全套尚待收尾执行。
- 未验收：真实桌面点击、真实 Claude 账号/权限边界、真实受控接力输出、停止按钮、完成释放、持续状态推送和外部会话接管；因此不关闭 #12 或 M4。

### #12 受控派发状态联动（2026-11-21）

- 前端只在 `dispatch_controlled_task` 请求持续期间短轮询 `workbench_snapshot`，回读后端已持久化的 `running`、`verifying`、`waitingInput`、`waitingApproval`、`pausing` 和 `recoveryRequired` 阶段；任务卡同时展示当前尝试事件，普通手动 CLI 不受影响。
- 新增回归覆盖 `verifying` 阶段的任务卡、阶段说明和已提交尝试；快照沿用账本 revision/generation 与任务文档 revision 的旧数据保护。前端全量 Vitest 87 passed，`pnpm typecheck`、`pnpm build`、目标文件 Prettier 和 `git diff --check` 通过。
- 这只是状态可观察性切片，不代表真实桌面持续推送、停止/完成释放、验收证据闸门或真实 Claude 账号权限已通过；`pnpm check` 仍受本机缺少 `python3` 影响，Windows `rustfmt`/`clippy` 仍由 CI 补验。

### #12 停止请求入口（2026-11-21）

- `dispatch_controlled_task` 现在后台启动既有顺序 relay，前端命令立即返回并继续读取持久状态；任务卡在 `running/verifying` 显示停止入口。
- 停止顺序由后端固定为“写入停止原因 → 请求进程控制 → 推进 `pausing`”；relay 在停止竞态中重新读取账本 revision，再写入 `RecoveryRequired`，避免旧票据覆盖停止后的新状态。
- 本地验证：Rust 单线程 152 passed / 2 ignored，停止证据定向测试通过，`cargo check`、前端测试 19 passed、lint、typecheck、build、Prettier 通过；尚未做真实桌面点击、真实 Claude 权限、停止后的用户验收和完成释放。`pnpm check` 仍因本机没有 `python3` 退出 1。

前序多会话切片（9eea1dc5）：从单个会话改为多个独立CLI会话；以下保留该切片的历史自动测试结果，原生现状以上方最新分屏段为准。新回归覆盖两个会话独立身份/选择、重复启动保护、后台退出归属、关闭互不影响、停止失败保留、退出竞争、自然退出释放缓存、关闭过程中切换与启动失败重试；App检查切换/新建页仍保留所有终端面板，后端检查运行会话禁止forget、已结束输出按ID释放。代码9eea1dc54dd9a2ba3693baf6d03b7086465447e0通过串行CI44726264171：前端61（两端）、Linux Rust123、Windows Rust114、TUI17；13项质量门通过。两端各2个ignored仍为既有子进程测试入口。新增10项前端和3项后端回归；当时原生未安装/验收，主Agent自检不能冒充独立审查。

### 双终端原生补验（真实Claude Code）

NSIS包绑定6a0615d4，安装器2,369,811 bytes、SHA256 `280d468e18dfabbda63c7989c4f1b63dae525ccc02ee805f2bf2619f1ccee5cc`；安装器PID36124退出0。实际应用10,460,672 bytes、SHA256 `ca4b394b800d8693594e21db0e375eac11dded396158e0c38e9fbeffe9326b7c`。

最初用同名离线程序测试布局，用户指出不是Claude Code；已停止应用36388和回显33464/10980，回收替身及缓存33,634,783 bytes，后续不得把此段当真实CLI验收。当前改用本机`C:/Users/Administrator/.local/bin/claude.exe`（378,067,616 bytes，`--version`为2.1.326，SHA256 `44e85ac6d3e36b924a0d631d3f69c13a6907491115d71e97c8eb6160c82b2aed`），没有读取或修改CLI账号配置，也未向CLI发送任务。

真实应用PID19268，两个原生Claude会话PID10520/21144。依次新建、左右分屏、选标签、切单屏再恢复、任务抽屉开关、850px窗口上下排列均取得UIA与截图；前后两个PID、父PID、可执行路径和创建时间完全相同。第三会话39604新建后原两进程仍在；结束确认默认聚焦取消，取消保留，确认后只有第三进程退出，原两进程继续存在并可重新分屏。原生控件Toggle/Selection/ExpandCollapse按支持模式调用，没有系统键盘或鼠标注入。

首个关闭探针在CLI初始化时未出现确认，未判通过；稳定后重试取得确认/取消/退出回读。拖动分隔线、键盘改比例、实际输入/IME/粘贴、模型回复、审批/CLI快捷键与恢复未做原生验收。分屏数值边界和状态转换由本轮前端回归覆盖，不能替代鼠标/键盘实测。当前仍#4进行中，不称真实CLI完整验收通过。

证据位于既有`E:/dw-modeling-template/.trash/2026-11-19`：`agentterm-split-native-acceptance.json`含哈希与断言；`agentterm-split-real-final.png`是真实双Claude截图，`agentterm-split-real-stacked.png`为窄窗口；进程前后回读文件与UIA均同前缀。真实两个空闲会话留在窗口供用户操作；没有派发模型任务。当前WebView缓存约69.16MiB，仍被该窗口使用，预算512MiB，E盘约93.81GiB可用；不能清理正在使用的数据，也不把回收站等同于物理空间释放。

前序单会话工作区5f08cdf0的CI44719966384、文档65b5281f的CI44721767144成功：前端51、Linux Rust120、Windows Rust111、TUI17。单会话布局打包44723791668已主动取消，没有下载/安装。以上是历史状态；现装应用已更新为上节6a0615d4分屏包。

旧ASCII缺数字结果尚未定位；后续系统键盘注入出现焦点干扰，测试字符进入用户聊天框，已停止此测试方法。不能据此认定产品丢字，也不能认定输入通过。只允许不会干扰用户输入的定向控件操作或隔离测试环境。旧布局复测应用17688/回显33464已停止，约11.29MiB自有临时文件回收；非本轮明确创建的小文件未处理。下文历史证据保留原时间与范围。

Herdr参考仅为实际查看官方仓库TUI截图与Code示例截图，并核对桌面README和示例RECIPE；没有安装运行Herdr，不以截图证明其运行行为，也不将Code固定只读编辑区当完整编辑器。

以下B1历史原生包绑定 `6deebcf73f080953387edae4458acea999e0ba13`，完整CI绑定 `e24ecfdd1b329b380436487cabfad0005deb5eff`，对应未合并草稿 PR #28。两提交之间只有两个Windows测试修正，运行时代码相同；后续文档更新不代表重新打包或运行。下方A1保留旧应用 `1e5f20d9475bca1a8aa2a1a11f98075d2ecc623e` 的历史证据。开发与复核由主 Agent 串行完成，未调用子 Agent，属于主 Agent 自检。

| 验证表面             | 证据                                                       | 当前结论                                               | 不能代替                  |
| -------------------- | ---------------------------------------------------------- | ------------------------------------------------------ | ------------------------- |
| 仓库质量门           | run `44664995322`；13项检查，Linux Rust120/前端32/TUI17    | PASS；2个ignored为被父测试调用的子进程入口             | 真实CLI、原生桌面交互     |
| Windows 后端与前端   | 同run的 `windows-frontend`；Rust111/前端32、类型检查与构建 | PASS；后端另有2个ignored子进程入口                     | WebView与原生文件选择     |
| 浏览器交互历史       | A1应用1e5f20d的CI页面，Playwright Extension、模拟IPC，14项 | PASS；仅属于旧前端                                     | B1恢复命令及真实文件系统  |
| Windows 打包/原生    | run `44657066531`；NSIS artifact `14593348909`             | 包/安装成功；B1保存、重启、预留接管/释放通过，见本节末 | 用户验收、完整暂停与恢复  |
| macOS 打包           | 同run desktop/TUI均成功，DMG artifact `14594266165`        | PASS；此前容量阻塞解除，Mac原生NOT RUN                 | 真机交互与权限验收        |
| 原生接力与运行中恢复 | 两种CLI账号/权限、受管按钮、停止与接续                     | NOT RUN / 尚未实现                                     | 离线测试进程不是真实Agent |

Windows NSIS 包名沿用 `AgentTerm_0.2.0-rc.1_x64-setup.exe`；验收必须同时核对run、提交和SHA-256，不能只看版本名。B1当时的包2,365,118 bytes，SHA-256 `ba35c63d81ee2214d63688ef2aa8de9af6caa92a04950dedce331cee0bfbfb98`。A1历史包为2,337,722 bytes，SHA-256 `f5f3e35105405e2065e04f1c423315240b1a1e1f1b371dbb26082e6f565cbbf8`。均未正式发布。

### A1 Windows 原生桌面结果（2026-11-20）

本段A1专属应用代码为 `1e5f20d`，历史原生控件由Windows UI Automation/Win32操作，调用真实原生IPC与文件系统；没有模拟IPC、启动新浏览器/CDP或调用子Agent。主实例PID38224、竞争实例30532、重启实例33872；收尾均已退出。

此前安装被Low完整性标签阻塞；用户处理后，02:15回读安装包标签为Medium（RID8192），SHA-256与上表一致。安装器PID3188退出0，实际安装 `E:\AgentTerm\app\agentterm.exe`（10,345,984 bytes，SHA-256 `3c57eef2c47dd081b30e4601d1ecbf1ce17560570af76f1bd12985f6073f455a`）与卸载程序。应用窗口实际打开；不再把安装权限列为当前阻塞。安装器退出太快，本轮未采集其进程完整性令牌，不将文件标签值冒充进程测量。

| 顺序 | 原生操作与实际证据                                                                                                                                                  | 结果                                         |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| 1    | 原生选择器登记已有 `E:\dw-modeling-template`，显式初始化默认账本；初始化前文件不存在，之后出现24字节头记录                                                          | PASS                                         |
| 2    | 首实例保存目标/负责人/范围/既有产物目录；快速第二次Invoke被拒绝；另一已打开实例为 `E:\AgentTerm` 提交被后端拒绝，两窗口显示同一taskId，账本只有一次reserved         | PASS；顺序竞争，非同时压力测试；没有持久排队 |
| 3    | 引用 `agentterm-native-artifact.md`，原生预览内容、字节数、SHA-256逐项与磁盘核对                                                                                    | PASS                                         |
| 4    | 改为版本二后刷新，旧预览报“文件内容已变化”；登记后两摘要独立显示，新预览正确；`../../AGENTS.md`被“只接受产物目录内的相对文件路径”拒绝；测试文件最后按备份原字节恢复 | PASS                                         |
| 5    | 原进程取消尚未派发预留，界面回读无主任务，账本追加idle；再次创建新预留，账本为generation2/revision3                                                                 | PASS                                         |
| 6a   | 受控终止两个已核验测试PID后重启；新进程显示同一taskId“待核实”，没有取消/登记/预留入口；账本重启前后哈希一致                                                         | PASS（异常重启保护）                         |
| 6b   | 重启后项目页显示“还没有项目”                                                                                                                                        | GAP：#6最小项目持久化并入#12恢复集成         |
| 6c   | 尝试操作托盘退出菜单但未取得可操作控件；本轮退出用受控进程终止                                                                                                      | 正常菜单退出NOT RUN，不能由异常重启替代      |

A1为**部分通过**，不宣布 #9～#11、恢复闭环或M4完成。真实CLI、Mac原生、正常退出、历史任务浏览和运行中恢复仍未验；未派发预留恢复见B1新证据。原生冲突提示“须排队”不表示已实现队列。

#### 本机证据与保留占用

证据均位于既有 `E:\dw-modeling-template\.trash\2026-11-19`；`agentterm-native-acceptance-session.json`汇总检查与各证据SHA-256，原生UI快照分别为claim、preview-v1、stale、preview-v2、boundary、cancel、restart-before、restarted、projects-after-restart的 `agentterm-native-*-uia.json`。两次任务文档与最终账本快照为 `agentterm-native-evidence-*.txt`；重启界面截图为 `agentterm-native-recovery.png`。

| 声明           | 出处                                     | 回读原文或结果                                                 |
| -------------- | ---------------------------------------- | -------------------------------------------------------------- |
| 仅一个占用     | claim UI快照与最终账本快照               | “已有主任务占用执行位置，当前任务须排队”；第一次只一条reserved |
| 版本失效拒绝   | stale UI快照                             | “文件内容已变化，当前内容不再属于此版本；请登记新版本”         |
| 越界拒绝       | boundary UI快照                          | “只接受产物目录内的相对文件路径”                               |
| 异常重启保留   | restarted UI快照与session中的账本SHA-256 | “待核实”；前后账本字节一致                                     |
| 项目持久化缺口 | projects-after-restart UI快照            | “还没有项目。点击「添加项目」，选择一个本地文件夹即可开始。”   |

A1当时保留task `task-38224-1795112161279866200-1795112776004138000`，项目 `E:\dw-modeling-template`，generation2/revision3、reserved、旧owner。默认账本为 `%LOCALAPPDATA%\agentterm-main-task-ledger.log`，文档位于同一既有目录。B1已通过新入口接管并取消该预留，再验证另一预留重启后释放；当前最终generation3/revision7、idle，原文档保留。没有删除或改用另一账本，详细新证据见B1。

#### 本轮缓存与收尾

预算：运行/临时缓存512 MiB，E盘低于5 GiB停止。实际WebView用户数据目录设在 `E:\AgentTerm\runtime\webview`，该目录实际产生文件；本轮未在D盘构建或下载运行时。原生界面截图与证据保留在上述已有目录。

收尾核对应用及其已识别WebView进程全部退出后，逐级审查专用目录无链接，再将空temp与runtime（285个文件，72,695,077 bytes，约69.33 MiB）送系统回收站；路径已不存在。最终磁盘整体余量C约58.54/D41.82/E37.96 GiB。回收不等于物理空间释放，不把其他进程的磁盘变化归因本任务；账本、测试文档、安装文件和证据保留。`agentterm-native-cleanup.json`为回读记录。

A1发现的项目持久化与未派发恢复缺口已由下方B1切片补验；下一实现为#12受管尝试的持久启动身份与停止核实。正常退出、运行中合法接续、残留进程和完成释放分别留证。主Agent完成声明-证据与机械检查；按用户禁止子Agent要求不调用独立评审，不称cc独立门禁PASS。

### 后续验收进入条件

- A2：B1打包44657066531已成功取得arm64 DMG/TUI；仍需实际Mac验证原生流程，缺运行环境时保留NOT RUN。
- A3：已完成路径/文件格式静态核查，见下方；Windows `.cmd/.ps1` 包装不符合当前适配器限制。实际启动须有明确测试入口和范围，不把产品测试当成开发委派，也不修改用户全局配置。
- B1/B2：按 [台账](tasks.md) 的 #12/#13 覆盖暂停、启动前后崩溃、残留、重复和迟到事件、证据失效、合法完成释放；离线子进程测试与真实 Agent 验收分开。
- B3/B4：安全停止、恢复、证据和工具权限通过后，才验证受管派发按钮、排队与两种真实 CLI 全流程。M4 仍须满足 #9～#14 原验收条件；当前报告不关闭这些功能。
- M5/M6：每项记录实际授权环境、业务对象与当前数据结果；本地 SQL、静态检查、草稿回读、发布态、实例完成和数据正确分别验收。

### A2 macOS 构建重试记录

首轮 job `135708662000`（desktop）与 `135708662319`（TUI）无 runner、无执行步骤；GitHub check annotations 明确报告多次未取得 hosted runner，并指出 macOS arm64 容量不足。这是调度资源失败，不是该次执行中的代码编译失败。

已执行一次 `gh run rerun 44566248894 --repo SophiaData/AgentTerm --failed`，应用提交仍为`1e5f20d`，Windows成功结果沿用。第2次desktop `135742304005`、TUI `135742303296`同样取消；annotations仍为未取得hosted runner与arm64容量不足，无构建步骤，整体failure。当前不再连续重试，不提高付费runner配置，也不重复触发Windows构建；等待runner资源可用后继续A2。

后续B1候选的44598629148及修正包44657066531均四项打包成功，macOS runner构建阻塞已解除。当前应用包以6deebcf/44657066531为准；未运行Mac桌面，旧包失败记录保留。

### A3 CLI 静态前置结果

| CLI    | 已核对入口                                                                        | 文件证据                                                                                  | 当前结论                                                                                 |
| ------ | --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Claude | `%USERPROFILE%\.local\bin\claude.exe`                                             | 普通 EXE，文件版本/产品版本 `2.1.326.0`，378,067,616 bytes                                | 符合原生文件格式前置；未运行 `--version`、未启动 Agent，账号、输出协议、hooks 与权限未验 |
| Cursor | `%LOCALAPPDATA%\cursor-agent\cursor-agent.ps1`，同目录 `.cmd` 存在、`.exe` 不存在 | `Get-Command cursor-agent` 命中 PowerShell 包装；仅检查路径与存在性，未读取包装正文或配置 | 不满足当前 Windows 适配器仅接受 EXE 的限制；不自动改用 shell 或扩大权限                  |

文件存在和 PE 版本不证明适配器协议兼容，也不证明具备只读隔离。两种 CLI 的真实接力仍为 NOT RUN；当前记录没有调用子 Agent。

## Single-main-task ledger (feature 9)

The ledger core uses only the Rust standard library. It can be tested independently without installing the desktop dependencies:

```text
rustc --edition 2024 --test src-tauri/src/task_ledger.rs --crate-name task_ledger -o <existing-directory>/task-ledger-tests
<existing-directory>/task-ledger-tests --test-threads=1
```

On Windows use an `.exe` output name. Set `AGENTTERM_LEDGER_TEST_DIR` to an existing disposable directory when desired; the tests otherwise use the existing OS temporary directory. They create uniquely named test files and do not create directories or delete files. Test artifacts are not credentials and are kept for inspection; use the established recoverable cleanup process.

Coverage includes competing threads and independent processes, duplicate and cross-project claims, retained occupancy after process exit, waiting/review/recovery states, stale generation/revision, cancellation limited to undispatched reservations, unknown schema, damaged/truncated records, invalid paths and capacity limits. The ignored `process_claim_helper` is a subprocess entry point used by the process tests, not a skipped acceptance check.

Windows standalone execution: 18 tests passed, with the helper invoked by process tests. A temporary mutation removing the lock acquisition made the OS-lock test fail (exit 101); the mutation is not committed. Independent review identified a first-initialization race; a deterministic test freezes initialization after file creation and proves other operations cannot observe the empty file. This test failed before the fix (exit 101). A stable companion lock now serializes initialization and all reads/writes before touching the data file; simultaneous first initialization and recovery from an empty companion lock are also covered. The normal source is recompiled and all 18 tests pass after the fix. Full desktop command integration and repository checks are run by PR CI; record their actual results in the PR.

This does not verify a task page, CLI dispatch, Teambition integration, safe stopping of external jobs, or real macOS/Windows desktop interaction. The native command wrapper additionally tests unregistered projects, immutable ledger binding, missing directories and restart ownership. Manual terminal sessions remain outside the ledger until dispatcher integration.

- `python scripts/verify_project.py` validates project instructions, skill metadata and local Markdown links.
- `python scripts/run_quality.py` runs configured commands in `project-policy.json` **without a shell**.
- An empty codebase can pass governance checks; when code appears, empty quality commands become an error.
- Add success, failure and relevant edge/regression cases; do not delete tests to silence failures.
- Treat `NOT RUN`, skipped tests and blocked integration tests honestly; never claim an installed runtime was validated by static checks alone.
- Record command, status, environment and evidence in every PR.

Stack examples (only use when applicable and installed): Python `python -m pytest -q`, Node `pnpm test`, Java `mvn test`, DBT `dbt test`. SQL engine tests require an appropriate isolated environment.

## Sequential CLI relay (feature 10 backend slice)

Run `cargo test --manifest-path src-tauri/Cargo.toml task_relay` and
`cargo test --manifest-path src-tauri/Cargo.toml task_process`, followed by `pnpm check`.
The process layer also supports a standalone Windows test build:

```text
rustc --edition 2024 --test src-tauri/src/task_process.rs --crate-name task_process -o <existing-directory>/task-process-tests.exe
<existing-directory>/task-process-tests.exe --test-threads=1
```

The seven Windows process checks cover actual stdin/output and process termination,
missing/invalid executables, nonzero exit, timeout, bounded output and a surviving
descendant. The ignored `process_fixture` is invoked as a real child by these tests.
Relay tests validate both adapter protocols with a compiled native CLI fixture,
including actual argument/stdin handling, structured result output, process exit
and sequential launch. Further tests cover competing dispatches, stale tickets,
changed ledger revision, wrong project/owner, missing CLIs, all process failure
classes, report identity/role/status/schema, blocked worker, reused review session
and a failed review retaining occupancy. Test files use existing OS temp directories;
no new directory or deletion is needed.

Fixtures do not authenticate or call an AI service. Record full CI and actual test
counts in the PR. Not verified: real Claude/Cursor accounts and installed versions,
macOS desktop interaction, CLI-side permission enforcement, escaped Unix processes,
Windows batch wrappers (deliberately rejected), running-attempt recovery/release or production
tools. Task UI and persisted report artifacts now have the separate feature 11
evidence below. The native API is not exposed to the
renderer until those runtime permissions are accepted; #10 remains pending acceptance.

## Task workbench and artifacts (feature 11)

Run the repository `pnpm check`. Focused checks are
`cargo test --manifest-path src-tauri/Cargo.toml task_document`,
`cargo test --manifest-path src-tauri/Cargo.toml task_commands`,
`cargo test --manifest-path src-tauri/Cargo.toml task_relay` and
`pnpm test -- src/taskWorkbench.test.tsx src/App.test.tsx`.

Backend coverage includes persistent plan reopen, immutable metadata, current
task/owner/version checks, invalid input before occupancy, duplicate/conflicting/
out-of-order events, checksum/truncation/schema failure, locked journals and explicit unlock with duplicated handles, existing
directories only, relative artifact boundaries, symlink rejection, byte/content
limits, version changes and stale preview refusal. Recorded relay tests persist
both stages and prove document failure before spawn or before handoff prevents
the next process. No real AI service, production SQL or project file write is used.

Frontend tests cover distinct main-task/attempt states, goal/owner/scope/version
display, duplicate/out-of-order event reduction, late snapshot/request rejection,
recovery-only viewing, missing-plan state, reservation-only cancellation, and
escaping report/file text. Static React rendering is not desktop interaction.
Record actual complete test counts and CI commit in the PR.

The `windows-frontend` PR job runs `pnpm test` and `pnpm build` on Windows.
This reproduces the case-insensitive module resolution used by the Windows
desktop build: `TaskWorkbench.tsx` and the old `taskWorkbench.ts` helper caused
TS1192/TS1261/TS2305/TS1149 in package run `44565167859`, although Linux quality
checks passed. The unchanged helper is now `workbenchState.ts`. A successful job
also retains the exact compiled frontend for seven days for browser interaction
acceptance. Browser checks with simulated IPC validate UI behavior only; they do
not validate the native ledger, file picker, CLI, or desktop WebView.

Manual acceptance using a package from the exact PR head (merge is not required):
open the task workbench, add
an existing project through the projects tab, explicitly initialize the local
ledger, reserve one task with an existing output directory, reference a small
existing SQL/report file and preview it. Change that disposable file externally,
refresh, and confirm the old version is refused before registering the new one.
Try another task while occupied; it must not claim a second slot. Cancel only an
undispatched reservation. No real CLI launch is available yet.

The 2026-11-20 browser pass covers 14 DOM interaction checks with simulated IPC:
initialization, simulated project selection, required fields, invalid-directory
error feedback, duplicate-submit suppression, hiding creation while occupied,
plan readback, plain-text preview, stale-version refusal, version listing,
refresh-failure disabled actions, recovery-only viewing and reservation cancel.
This is frontend evidence only; backend behavior is simulated and cannot be
counted as a native filesystem or permission test.

Unit/CI tests alone do not verify live desktop interaction; Windows component evidence is recorded in A1 above. Still unverified: macOS live WebView and file picker interaction,
real CLI permissions and accounts, historical-task browsing, automatic refresh,
running-attempt recovery/release or tool-side production boundaries. B1 separately verifies undispatched reservation recovery below.

## V2 gate

- `TEMPLATE_VERSION` and `project-policy.json.template_version` must agree.
- Once application source exists, `quality_checks` must include at least one
  test check, with an argv array. `lint`/`build` alone do not replace tests.
- The runner rejects obvious placeholder commands such as `echo` or `true`.
  It cannot determine whether arbitrary test suites are meaningful; code review
  and branch policy must still verify changes and enforcement.
- Template contract tests run in CI before repository-specific checks.
- Repository owners must configure real dependency installation and any secret
  fixtures through appropriately restricted GitHub Actions environments.

## B1 项目持久化与未派发预留恢复（2026-11-20）

本节为新实现的验收记录，不能沿用上方旧包A1结果。主Agent单线程实施与自检，不调用子Agent。

- 本地Windows独立账本：`rustc --edition 2024 --test src-tauri/src/task_ledger.rs --crate-name task_ledger -o <existing-directory>/ledger-tests.exe`；`ledger-tests.exe --test-threads=1` → 24 passed，1 ignored helper。真实子进程退出、旧票据/owner、并发接管、未知/存活/复用PID、运行中拒绝恢复、损坏及截断均覆盖。
- 完整检查须执行 `pnpm check`；项目存储覆盖重开、多实例读取、连续追加与重开、重复项/未知schema/损坏/超限、截断尾部、摘要/版本不匹配、旧pending残留、锁冲突、非法目录与软链接。命令层覆盖文档保留、缺项目拒绝接管、释放保留记录、已有执行事件拒绝恢复；前端覆盖允许的按钮和运行中禁止按钮。首候选de4a28f的CI44596777931与打包44598629148全部通过；本机安装后的项目存储rename失败，见下方原生修正记录，不能据此判新功能通过。
- 新包6deebcf原生通过：项目保存及重启重载；旧预留接管后计划哈希不变且可取消；第二实例接管存活owner被拒、账本字节不变；取消后新建预留、异常重启仍占用、核实释放后回到可创建任务表单且文档不变。缺项目拒绝来自de4a28f原生记录；损坏/截断等由自动测试覆盖，未改真实项目文件做原生破坏试验。真实默认账本只通过产品入口操作。
- 接管写入新阶段recoveredReserved，旧版本遇到该历史记录失败关闭；应用回滚不能直接继续使用已接管账本，需保留原件并核实。未接管的schema1历史正常读取，不静默重写。
- 当前恢复仅限从未派发状态。正在执行/验收/等待/暂停/未知状态均不由该入口释放；没有停止运行进程、撤回外部作业或自动重派的能力。正常托盘退出和最后工具记忆仍NOT RUN/未实现。

### 原生发现与修正：项目存储重命名失败

2026-11-20首候选de4a28f安装并打开后，旧任务读取及“缺项目拒绝接管”通过，账本不变；添加项目生成137字节pending，但目标项目文件未生成。独立原生Rust探针在同一实际目录验证create/write/sync成功、rename返回 `CrossesDevices / os error 17`。未确定底层文件系统为何报告跨设备，不归因于特定软件。失败pending已按内容/哈希备份，任务计划和账本未修改。

修正为同一路径受锁追加schema2完整快照，连续revision与SHA-256校验；不依赖rename。半条追加、未知版本、错摘要/重复revision一律停止且保留原文件，不静默回滚旧快照。保留1 MiB总日志/200项目上限。旧schema1单文件兼容读取并保留原字节；旧pending仍需先核实、备份，不能自动导入或清空。#6原验收标准不修改，当前替换策略与完整记忆功能的验收限制明确记录。

该修正的CI与Windows原生结果如下，de4a28f失败不被覆盖为PASS。

### B1 修正包与原生结果

应用6deebcf的打包run44657066531全部成功。Windows archive artifact14593348909共2,365,300 bytes，SHA-256 `3b10e71dd5d507e1263c51c7c740dca413459ea44ed4f99044366b3b73d413bc`；单一NSIS文件2,365,118 bytes，摘要见本页首段。静默安装退出0，`E:\AgentTerm\app\agentterm.exe`为10,458,624 bytes，SHA-256 `191a5c846226bd43f696c4cf9d7e03917e73ad20b98e5fc53e8486c8de52cf63`。安装前应用、默认账本及旧任务文档已备份。

CI44664995322绑定e24ecfdd：13项检查通过，Linux后端120/Windows后端111/前端32/TUI17；两端各2个ignored为父测试实际调用的子进程入口。6deebcf→e24ecfdd仅补测试FakeChild的Windows句柄方法与规范根路径期望，不改运行时代码。首次新增Windows后端检查发现的编译/断言失败保留为失败记录，未跳过测试。

| 原生步骤           | 实际结果                                                                                                                                  | 证据文件（统一前缀 `agentterm-recovery-journal-`）   |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| 原生选择已有项目   | schema2/revision1快照落盘，无pending；页面显示项目                                                                                        | `project-saved-uia.json`                             |
| 接管A1旧预留       | taskId/generation2不变，revision3→4、recoveredReserved；计划SHA-256仍为`376bfcd884d8d6483101a0981dad1b5710f3f32a1ad614591292b4c51afcfffb` | `takeover-uia.json`、`acceptance.json`               |
| 存活进程阻止抢占   | PID21188仍在时，PID35028请求接管被后端拒绝；账本SHA-256仍为`e2186f6848c597811beefd2e864b099438da3ba90b57276c033446d02e3fd3fa`             | `live-owner-blocked-uia.json`、`second-session.json` |
| 取消后新建预留     | revision5为idle，随后generation3/revision6为reserved                                                                                      | `cancel-uia.json`、`release-plan-uia.json`           |
| 受控异常终止后重开 | PID38764显示同一taskId待核实；项目列表重载成功                                                                                            | `restarted-uia.json`、`restarted-projects-uia.json`  |
| 明确核实释放       | generation3/revision7为idle；任务文档和项目文件哈希不变，创建表单重新可用                                                                 | `released-uia.json`、`restart-evidence.json`         |

第二实例接管被拒后，错误态按现有规则禁用任务操作，需刷新再重试；后续“释放”点击因按钮禁用未实际提交，不记为另一项原生拒绝测试。选择项目时先确认应用窗口在前台，再核对实际选中值；只给控件焦点而未激活窗口的键盘操作未算通过。未启动真实CLI，未写生产或Teambition。

证据目录仍为既有 `E:\dw-modeling-template\.trash\2026-11-19`。当前账本idle、文档保留；受控终止测试应用后，其7个已识别应用/WebView进程均退出。将72,777,786 bytes（约69.41 MiB）专用WebView缓存和空temp送回收站；11:10磁盘回读C57.46/D41.82/E35.46 GiB。回收不算物理空间释放。汇总为 `agentterm-recovery-journal-acceptance.json`、`agentterm-recovery-journal-cleanup.json`，CI为 `agentterm-recovery-ci-evidence.json`。

此切片不关闭#6/#12或M4。正常托盘退出、Mac原生、真实CLI权限、运行中停止/接续与外部作业撤销仍NOT RUN/未实现。下一项先实现启动意图、实际启动身份和停止确认，并测试崩溃窗口、残留、重复请求和迟到回报；未知状态继续占用。

## 任务页交互优化（2026-11-20）

本轮只改前端现有流程，后端协议及授权边界不变。检查命令仍为`pnpm check`；新增回归覆盖唯一项目选择、已移除选择不自动替换、空白计划拒绝、读失败禁用与操作失败可纠正、预览摘要匹配、错误执行状态文案与取消确认初始不可直接提交。

应用提交 `cc9250dd2017744ba1aa5001a4d72cfe8e09e743` 的CI44684766030两个job成功：13项检查、Linux后端120/Windows后端111/前端37/TUI17；两端后端各2个ignored为子进程测试入口。这个run早于新增“测试单worker”的明确要求，不追记为串行。提交ce3dd400设置Vitest单worker/禁止文件并行、Rust测试与构建各1线程/任务、Windows job依赖Linux；串行run44687258466两个job均通过，数量同上；Linux于06:27:49Z结束，Windows于06:27:50Z开始，实际顺序已核对，日志确认单worker与Rust单线程设置。它仅改测试配置，不改变应用包运行时代码。

使用CI前端artifact14606191496（168,914 bytes，SHA-256 `b3cc6fc364feecd3b82a8627216cc86f223989cbdda741593327e2d9d16d1808`），在已连接Playwright Extension的本地专用标签执行18项交互验证，全部PASS。后端为明确模拟IPC，没有访问真实项目、执行CLI或生产调用。

| 交互组     | 已核对的结果                                                                                      |
| ---------- | ------------------------------------------------------------------------------------------------- |
| 首次使用   | 启用任务记录；在工作台添加项目并自动选中                                                          |
| 计划输入   | 切页往返保留目标/范围；错误目录保存失败后输入保留且可修正；双击只提交一次；保存后显示真实能力限制 |
| 文件与错误 | 错路径可纠正；预览按纯文本显示；旧版拒绝后其他任务操作仍可用；读取失败禁用，重新读取成功后恢复    |
| 取消与恢复 | 取消需确认并聚焦；返回不取消；窗口focus核对归属；拒绝接管后可重试；释放需确认，确认后回到空表单   |
| 布局       | 390px任务页和计划表单无横向溢出；1100px截图已视觉检查                                             |

一次长evaluate工具调用超时，未按超时结果宣告通过；连接恢复后读取实际已完成条目，并逐步补齐剩余检查。证据在既有 `E:\dw-modeling-template\.trash\2026-11-19`：`agentterm-ux-browser-results.txt`、`agentterm-ux-task-desktop.png`、`agentterm-ux-plan-desktop.png`，前端包绑定见 `agentterm-ux-frontend-evidence.json`。

Windows/macOS桌面与TUI打包run44684947681四项成功。Windows archive artifact14605584167为2,370,499 bytes，SHA-256 `56f9f70510993f958f35373cb577d1cd54266520182aeef0a04bb658c021bb13`；单一NSIS为2,370,317 bytes，SHA-256 `7e1de9721e15bdf9cbc9cfa73bbd6d1408985c7e04501cc0bb1f58d99def156c`。安装在既有 `E:\AgentTerm\app`，新EXE为10,462,720 bytes，SHA-256 `588da88257c9cf33260cbc42b14277d5ffb68bd3bd3de41685b41abfb06fd2da`。安装器超出首次20秒等待后退出，退出码未捕获；安装成功依据为实际字节变更及新版UI运行，不伪造exit0。

**本机状态变化与原生限制：** UX安装前默认 `agentterm-main-task-ledger.log`、`agentterm-projects.json`及对应锁文件均不存在，原因未查明；B1旧应用EXE哈希仍正确。未搜索其他私人目录、重建数据或用旧备份替换当前状态。原生PID19632打开后显示首次启用引导，工作台→独立终端→工作台切换通过，4个数据路径依然不存在。完整保存/文件/恢复操作未在新包重新原生验收，不能将18项模拟IPC作为替代。证据 `agentterm-ux-native-package.json`、`agentterm-ux-native-acceptance.json`及3份原生UI快照。

本轮应用和专用WebView退出后，9,377,443 bytes（约8.94 MiB）缓存与空temp移回收站；14:27磁盘D41.82/E35.00 GiB。预览服务18429与本轮标签已关闭。回收不算物理空间释放，未清默认任务数据。正常托盘退出、Mac原生、真实CLI、完整运行中恢复仍未验；用户验收、合并和正式发布未进行。

## CLI交互修复验收（2026-11-20，自动检查通过、交互待验）

代码提交 `3b40d8e109b72164c2b5dffb4e3c4b9dcbc9a38f`，草稿PR30，基于PR29。主Agent串行实施与自检，无子Agent。

| 表面             | 结果与证据                                                                                                                    | 限制                                                 |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Linux质量门      | CI44701366234，pnpm check全部13项通过，前端50、Rust120、TUI17                                                                 | 2个ignored为既有子进程测试入口                       |
| Windows          | 同run，前端50通过、类型检查与构建通过、Rust111通过                                                                            | 2个ignored为既有子进程入口；不是桌面验收             |
| 新增回归         | 11项通信测试：快照重叠、提前退出、迟到订阅/快照、订阅失败、快照失败、顺序输入、失败不重发、输入/输出上限、超时；2项路径测试   | 合计前端由37增至50；未新增DOM依赖                    |
| 前端产物         | artifact14614110431，170466 bytes，SHA256 6fc6711f3a2f88bb6c191f1e936107090e471c89a3de3cacb190e4140fdc9c8d                    | 原始CI产物，不是桌面安装包                           |
| 实际页面         | BLOCKED，0项通过；后台预览服务Start-Process被自动审批拒绝，未返回具体原因；file协议与本地文件选择也被Playwright Extension拒绝 | 没有绕过限制；自有空白验收标签已关闭                 |
| 真实CLI/原生桌面 | NOT RUN；未构建新包、未改本机已安装应用或CLI账号配置                                                                          | 输入/输出/关闭的真实PTY行为、Mac桌面和用户验收均未验 |

前4次候选检查分别暴露格式、lint、格式和测试mock泛型问题，均已修正；最终候选两端通过，不改写历史失败记录。改动只有13个文件，2个新增文件均位于既有src/terminal，无新依赖、后端修改或新目录。

尚需实际页面检查切页后同一终端保持、导航状态、中文输入、输入失败重连不重发、停止确认/失败保留/自然退出竞争、重复点击及窄屏布局；没有证据不宣布CLI体验验收完成。受管派发、进程树恢复和工具权限沿原计划继续。

## 原生补验与用户截图纠正（2026-11-20）

PR30最终文档CI44704655402成功；ace5f3ba仅更改串行/可选平台打包，CI44712895553成功，Windows-only打包44714802656成功，artifact14620180026。安装器2371061 bytes、SHA256 1af6d275016d81d4932ff49f46bdb9bc3f9de7de590c3ef17fe6174a905934ce，退出0；实际应用10464256 bytes。本轮旧包原生测试PID29752、回显PID24476，输入仅为固定测试文本，无模型调用。项目通过原生选择器登记E:/AgentTerm，任务账本未初始化。

回显首屏、中文输入、切回任务页再返回后PID和输出保留、结束确认及停止后PID消失有原生UIA/截图证据。两次ASCII输入分别预期CLI_TEST_123、ASCII_1234567890，但截图分别显示CLI_TEST_23、ASCII_234567890：存在缺字符，原因尚未定位，不能将全部输入验收标PASS；也没有真实AI CLI审批/快捷键/恢复证据。用户纠正产品方向后停止测试应用和回显进程。

新的项目/CLI会话工作区修改默认入口，任务记录改辅助抽屉；本轮默认入口与外部会话边界回归已通过，合计前端51项；CI44719966384两端成功，实际包和真实CLI仍待验收。旧布局截图和回显不冒充新工作区验收。全程主Agent顺序实施与自检，无子Agent；已知ASCII问题和已有会话接管仍明确未解决。

## 2026-12-10 · 单机 Worker → Reviewer Bot 工作流视图

- 默认工作区将任务列界面替换为真实账本驱动的单机接力流程：Worker、Reviewer、结果节点从 `workbench_snapshot` 的 active phase、queue 与 document.events 读状态，点击节点进入已有任务控制台；空队列显示建单入口。没有新增执行状态或 Rust 接口。
- 后端现有 runner 顺序启动 Worker 与 Reviewer 两个独立 CLI 进程，传入只读无工具请求并记录 step_id=worker/reviewer 事件；受控派发目前只接受同项目已关联的 Claude Code 会话，且单主任务占用不释放直至人工核验。
- UI 回归覆盖节点状态映射和节点进入任务控制台；全量前端 Vitest 27 文件 273 条通过，ESLint、TypeScript、Vite build 和 git diff --check 通过。本轮未运行真实 Tauri 工作流，未验证真实 CLI 审批、写文件或最终交付；未改 Rust。
- 能力边界：固定单机 Worker→Reviewer 顺序接力与任务队列可视化；没有 Bot 独立人设/引擎配置、自由画布/DAG、并行 worker、跨主机授权或后台 Watch。

## 2026-12-11 · 真实 Bot 接力验收

- 隔离 Tauri 副本已成功编译，但 WebView2 初始化未创建主窗口，因此没有操作用户窗口、鼠标、键盘或桌面焦点；GUI 建单、会话关联和界面触发路径未验收。
- 直接使用 AgentTerm 实际 Claude 受限参数的单次探针返回了 success envelope，但结果文本不符合本地 `task_relay::parse` 的严格 Report JSON 契约，单次探针因此未进入 Reviewer。
- 随后使用同一真实 Claude CLI 和临时账本调用现有 `run_recorded`：Worker 与 Reviewer 均返回合规报告，账本持久记录了 `worker`/`reviewer` 各自的 Running、Reported 事件共 4 条，最终主任务阶段为 `WaitingInput`，测试通过。临时验收测试已从源码移除，未修改产品 Rust 代码。
- 结论：真实本机 Worker → Reviewer runner 已通过；完整 Tauri GUI 建单、关联会话、点击触发到交付仍未验收。

## 2026-12-11 · 可编辑 Bot 画布切片

本段是持久化 DAG 合入前的切片。当前行为以同日 handoff 与 `d534e5f` 为准：工作流写入任务文档，有图任务按拓扑串行执行。

- 默认 Bot 工作流页新增会话内可编辑画布：可新增、选中、删除自定义 Bot，并从选中节点建立本地有向连线；真实 Worker/Reviewer 节点和任务控制台入口保留。
- 写本段时画布状态只在页面会话内保存，后端 runner 仍固定执行 Worker → Reviewer。
- 4 条画布/流程入口定向测试通过；完整前端 27 个文件、274 条测试通过，ESLint、TypeScript、Vite build 和 diff 检查通过。

## 2026-12-11 · 隔离 Tauri 启动失败核对

- 检索范围：`docs/`、`scripts/`、`.github/workflows/quality.yml`、`.github/workflows/packages.yml`、`src-tauri/build.rs`、`src-tauri/tauri.conf.json`。没有 2026-12-11 的编译命令、`msvc`/`gnu` 选择、exe 路径或 `WebView2Loader.dll` 拷贝。上文只写「隔离 Tauri 副本已成功编译」。
- 2026-12-05 成功打开的源码窗口路径是 `src-tauri/target/debug/agentterm.exe`，临时 identifier 为 `com.sophiadata.agentterm.dev`。当前 `tauri.conf.json` 仍是 `com.sophiadata.agentterm`，仓库中没有该临时 identifier 的实现。
- CI：`quality.yml` 的 `windows-frontend` 使用 `windows-latest` 与 rust `1.90.0`，不设置 gnu target，原先只跑 `pnpm check`。`packages.yml` 上传 `src-tauri/target/release/agentterm.exe`，没有拷贝 `WebView2Loader.dll`。2026-12-04 成功的 run `47292479166` 的 Windows job 步骤到「Run all project quality checks on Windows」为止，没有启动桌面程序。
- `0xC0000139` 是 `STATUS_ENTRYPOINT_NOT_FOUND`。2026-11-24 记录与修复前的 `build.rs` 把它对应到缺少 Common Controls v6 清单。修复前所有 Windows 目标都 `new_without_app_manifest()`，链接器嵌入只在 `msvc`。`windows-gnu` 主程序因此没有这份清单。`webview2-com-sys` 0.39.1 对非 MSVC 动态链接 `WebView2Loader.dll`。当天现场是不是 GNU，没有记录。
- 修复：`src-tauri/windows_manifest_plan.rs` 让非 MSVC 保留 tauri 默认清单，MSVC 继续嵌入 `windows-app-manifest.xml`，清单文件缺失则构建失败。`scripts/inspect-windows-manifest.ps1` 在 Windows CI 中编译 debug `agentterm.exe`，用 `mt.exe` 核对清单，并用 `dumpbin /DEPENDENTS` 确认不导入 `WebView2Loader.dll`。脚本不启动 exe。清单检查通过也不等于 GUI 验收。
- 本地命令：`cargo +1.90.0 test --manifest-path src-tauri/Cargo.toml --lib -- --test-threads=1` 为 288 passed、0 failed、4 ignored。故意让非 MSVC 也走嵌入后，`msvc_embeds_and_other_windows_targets_keep_the_default` 失败（exit 101），已改回。Linux 上 `cargo +1.90.0 clippy --manifest-path src-tauri/Cargo.toml -- -D warnings` 通过。`python3 scripts/verify_project.py` 另计。
- Windows job `48756057080` 在 `pnpm check` 的 clippy 阶段失败：构建脚本编译 `windows_manifest_plan.rs` 时，`manifest_declares_common_controls_v6` 未被调用，`-D dead-code` 报错。随后改为嵌入前读取清单并调用该检查。
- 提交 `ea0ac0c` 的 run [48758764051](https://github.com/SophiaData/AgentTerm/actions/runs/48758764051) 两个 job 都成功。Windows 步骤 `Inspect Windows executable manifest` 打印 `host: x86_64-pc-windows-msvc`，以及 `PASS: ...\src-tauri\target\debug\agentterm.exe embeds Common Controls v6. The executable was not started.` 和 `PASS: agentterm.exe does not import WebView2Loader.dll.` 同一 job 的 Rust library 为 284 passed、0 failed、4 ignored。程序没有启动，这不是 GUI 验收。
- 本环境 `uname -srm` 为 `Linux 6.12.115+ x86_64`，没有 wine 和 WebView2。没有启动 Tauri。建单、关联会话、点击节点、界面触发均未跑。有图路径不写 evidence gate。
- macOS run `48759621266` 的 `src/acp/AcpComposer.test.tsx` 在寻找名为「发送」的按钮时失败，当时按钮文案是「发送中…」，草稿「保留文字和图」和附件 `keep.png` 仍在。`submitPrompt` 在 `await onSendPrompt` 返回前保持 `sending`，`finally` 里才改回「发送」。失败的发送不会清空草稿。本地对未修改的该用例执行 `pnpm exec vitest run src/acp/AcpComposer.test.tsx --maxWorkers=1 --no-file-parallelism -t "keeps draft and images"` 15 次全部通过。测试已改为等按钮回到可点击的「发送」后再重试，并仍断言草稿、附件和第二次发送内容。修改后同一命令 10 次通过；整文件 18 条通过。
- 提交 `0e9c7c8` 的 run [48763443868](https://github.com/SophiaData/AgentTerm/actions/runs/48763443868)：`windows-frontend` 于 10:28:45Z 成功，`quality (macos-latest)` 于 10:33:24Z 成功。启动日志为 `LAUNCH_RESULT alive=True window=True hwnd=131590 exit= hex=`，随后 `taskkill` 结束进程。stdout 和 stderr 为空。没有建单、关联、点击节点或触发执行。
- 提交 `d57d273` 的 run [48767488675](https://github.com/SophiaData/AgentTerm/actions/runs/48767488675)：macOS 于 10:59:22Z 成功。Windows 驱动步骤使用 `https://msedgedriver.microsoft.com/158.0.4370.61/edgedriver_win64.zip`，装上 `tauri-driver` 2.1.0 后运行了 `node scripts/drive-windows-gui.mjs`。会话没有建成，日志是 `session not created: DevToolsActivePort file doesn't exist`。`GUI_ACCEPTANCE create=false link=false click=false trigger=false`。
- 提交 `fc68092` 的 run [48769231383](https://github.com/SophiaData/AgentTerm/actions/runs/48769231383) 把同一驱动改到中等完整性后，Windows job `149928933022` 的驱动日志是：`GUI_STEP name=session result=opened`，`window result=visible`，`click-node result=selected-canvas-node`，`open-console result=clicked`，`enable-ledger result=clicked`，`add-project result=native-dialog-requested`，`create-task result=blocked detail=保存任务计划 stays disabled until a project exists`，`link-session result=not-shown detail=no running same-project CLI session on this runner`，`trigger result=not-shown detail=受控执行 requires a linked running Claude Code session`。汇总为 `GUI_ACCEPTANCE create=false link=false click=true trigger=false`。步骤以退出码 1 结束。建单没有保存，关联和触发没有点到。这次 `click=true` 不能算点中节点：同一步的 `detail=http=404`，脚本在点击失败时仍把属性面板存在记成 `selected-canvas-node`，元素查找还会把非 200 响应里的文字当成元素。随后改为只有点击本身返回 200，且点击前没有「Bot 节点属性」、点击后才出现，才记为选中。项目改为点「添加项目」后用界面自动化完成标题为「选择项目文件夹」的系统对话框；对话框没完成就不记为已添加。运行器上没有已安装的 Claude Code 时不启动会话。
- 提交 `ad8c747` 的 run [48770806333](https://github.com/SophiaData/AgentTerm/actions/runs/48770806333)：macOS 成功。Windows job `149934197065` 打开了 WebDriver 会话 `8cad1a4ba46cdf3bafcbc2c31e2ca6fe`，约 8 秒后仍找不到按钮「打开任务控制台」。日志是 `window result=missing-console-button`，`GUI_ACCEPTANCE create=false link=false click=false trigger=false`，步骤退出码 1。没有点节点，没有完成文件夹对话框，没有保存任务。随后把查找按钮的等待加到 30 秒，找不到时记下窗口标题和可见文字。
- 提交 `0bbedc5` 的 run [48772293232](https://github.com/SophiaData/AgentTerm/actions/runs/48772293232)：macOS 成功。Windows job `149939240128` 打开会话 `7809b18090cb1381fc84432bfa90ac05` 后等了 30 秒。窗口标题是 `localhost`，页面是 Chromium 的错误页，不是 AgentTerm。`cargo build` 的调试程序没有启用 tauri 的 `custom-protocol`，窗口加载的是 `devUrl` `http://localhost:1420`，当时没有页面服务。`GUI_ACCEPTANCE create=false link=false click=false trigger=false`，步骤退出码 1。没有点节点，没有完成文件夹对话框，没有保存任务。`fc68092` 里除节点点击明确返回 HTTP 404 外，打开控制台、启用记录和添加项目都没有核对点击的 HTTP 状态，不能当作这些操作已经成功。随后在打开窗口前先启动本仓库的 Vite，让调试窗口加载这个开发页。
- 提交 `53fdd39` 的 run [48773343793](https://github.com/SophiaData/AgentTerm/actions/runs/48773343793)：macOS 成功。Windows job `149942839820` 先记下 `frontend result=dev-server`，然后 `session result=opened`、`window result=visible`。`click-node result=selected-canvas-node detail=http=200 editor-before=false editor-after=true`。`open-console` 和 `enable-ledger` 的点击都是 HTTP 200。`add-project result=click-failed detail=http=400`，`open-home result=click-failed detail=http=400`。对话框没有完成，任务没有保存。这一步还没有打开 CLI 选择页，不能据此说运行器没有 Claude Code。`GUI_ACCEPTANCE create=false link=false click=true trigger=false`，步骤退出码 1。随后改为等按钮可点后再点，并记下失败响应。
- 提交 `9be2569` 的 run [48774277245](https://github.com/SophiaData/AgentTerm/actions/runs/48774277245)：macOS 成功。Windows job `149945994892` 里节点点击仍是 `http=200 editor-before=false editor-after=true`。打开任务控制台和启用任务记录的点击也是 HTTP 200。添加项目之后，界面自动化 12 秒内没有找到标题为「选择项目文件夹」的顶层窗口；当时可见窗口是 AgentTerm、`com.sophiadata.agentterm-siw`、GitHub hosted-compute-agent 和 Program Manager。任务没有保存。新建会话的指针点击被挡住，位置是 (184, 200)，脚本点击返回 true，但 CLI 选择页没有出现，所以没有启动会话。`GUI_ACCEPTANCE create=false link=false click=true trigger=false`，步骤退出码 1。
- 提交 `6db232e` 的 run [48775347795](https://github.com/SophiaData/AgentTerm/actions/runs/48775347795)：macOS 成功。Windows job `149949684953` 里添加项目的指针点击成功。可见窗口中有 `class=#32770`、标题为七个字符的对话框，日志因代码页显示成问号；旁边还有标题为 System Properties 的 `#32770`。脚本按中文标题比较，Windows PowerShell 没有按 UTF-8 读脚本，因此记成 `DIALOG_NOT_FOUND`。任务没有保存，会话没有启动。节点点击仍是 `http=200 editor-before=false editor-after=true`。随后改为按窗口类选择那个对话框，按钮名称用英文 `Select Folder` 或对应的字符码。
- 提交 `f1d7129` 的 run [48776050181](https://github.com/SophiaData/AgentTerm/actions/runs/48776050181)：macOS 成功。Windows job `149952078689` 找到了对话框 `DIALOG_HWND 66134 class=#32770`。窗口标题的字符码是七个 `003F`。按钮字符码能认出 Help、View Slider、Organize、New folder、Filter dropdown 和 Search。日志在这里被截断，脚本没有打印 `DIALOG_INVOKED`，任务没有保存，会话没有启动。节点点击仍是 `http=200 editor-before=false editor-after=true`。随后改为保留对话框输出的末尾，并接受 `Select Folder`、`Choose Folder`、`Open` 或 `OK`。
- 提交 `54d5949` 的 run [48776972953](https://github.com/SophiaData/AgentTerm/actions/runs/48776972953) 在 Prettier 检查 `scripts/drive-windows-gui.mjs` 时失败，Windows 驱动没有运行。
- 提交 `9ddf04e` 的 run [48777250802](https://github.com/SophiaData/AgentTerm/actions/runs/48777250802)：macOS 成功。Windows job `149956199212` 打开对话框 `DIALOG_HWND 131602`。`FILENAME_SET` 写进的是最后一个编辑框，名称是 Search Box；其它编辑框是 Name、Date modified、Type、Size。按钮只有 Help、View Slider、Organize、New folder、Filter dropdown 和 Search，没有 Select Folder，所以 `SELECT_BUTTON_NOT_FOUND`。任务没有保存，会话没有启动。节点点击仍是 `http=200 editor-before=false editor-after=true`。随后改为向对话框控件 1148 写入路径、向控件 1 发送确认，并等到该窗口关闭才算完成。
- 提交 `f2c6369` 的 run [48778218364](https://github.com/SophiaData/AgentTerm/actions/runs/48778218364)：macOS 成功。Windows job `149959541230` 找到对话框后，控件 1148 不存在（`edit=0`），确认按钮存在（`accept=66100`）。脚本因此停在 `DLG_ITEM_MISSING`，没有关闭对话框，任务没有保存。打开「新建会话」后的可见文字是「从一个项目开始」和「添加项目」，CLI 列表还没出现。节点点击仍是 `http=200 editor-before=false editor-after=true`。随后改为先列出对话框里的编辑框和组合框，没有 1148 时写入组合框，再点确认按钮。
- 提交 `79c24c1` 的 run [48779279222](https://github.com/SophiaData/AgentTerm/actions/runs/48779279222)：macOS 成功。Windows job `149963130304` 的驱动日志是：`click-node` 为 `http=200 editor-before=false editor-after=true`；`add-project result=dialog-completed`，对话框 `DIALOG_HWND 524426` 已关闭，路径写进了 `ComboBox` `66254`；`create-task result=saved`，保存点击 HTTP 200，页面出现「任务计划已保存」。打开新建会话后的可见文字是「在 Documents 中打开 Agent」和 `C:\Users\runneradmin\Documents`，以及 Claude Code、Codex、Agy、DSH 都是「未安装」，并有「尚未找到可用 CLI」。没有启动会话。`link-session result=not-shown`，`trigger result=not-shown`。`GUI_ACCEPTANCE create=true link=false click=true trigger=false`。步骤退出码 1。控制台里的项目是运行器的 Documents，不是脚本准备的临时目录。
- 提交 `d653333` 的 run [48780983335](https://github.com/SophiaData/AgentTerm/actions/runs/48780983335)：macOS 和 Windows 都成功。Windows job `149969035969` 把 `scripts/ci-fixture-cli/claude.cmd` 放到 PATH 前面。这是夹具，不是 Claude Code。它只回应 `--version`，然后一直等待，并在窗口里打印 `fixture-cli: no model`。`project-path result=documents-not-prepared-folder`，准备的目录是 `D:\a\_temp\agentterm-gui-drive\project`，对话框选中的仍是 Documents。`claude-tool result=fixture-installed`。`start-session result=fixture-clicked`，两次点击都是 HTTP 200。`session-text result=fixture-visible`。任务侧栏打开后，`link-session result=clicked` 且 HTTP 200，`trigger result=clicked` 且 HTTP 200。点击后 8 秒，`execution result=running`。页面仍显示夹具进程在运行，并写着它不执行任务、也不报告成功。没有看到任务完成。`GUI_ACCEPTANCE create=true link=true click=true trigger=true`。这只说明四个界面动作点到了，不是一次真实模型执行成功。
- 提交 `73151af` 的 run [48782758531](https://github.com/SophiaData/AgentTerm/actions/runs/48782758531)：macOS 成功，Windows job `149975259193` 失败。文件名输入框读回的文字就是准备目录 `D:\a\_temp\agentterm-gui-drive\project`，日志是 `PATH_APPLIED` 和 `DIALOG_CLOSED`。界面随后显示的项目仍是 `C:\Users\runneradmin\Documents`，`project-path result=documents-not-prepared-folder`。这不能算选中了准备目录。夹具进程显示「已退出：Exited with code 1」。任务区截到的文字停在「受控执行已提交，正在跟踪执行与停」，50 秒内没有出现「待核实」。`save-workflow result=not-saved`。`GUI_ACCEPTANCE create=false link=true click=true trigger=true execution=false outcome=not-observed`。
- 提交 `0eff5bf` 的 run [48784112089](https://github.com/SophiaData/AgentTerm/actions/runs/48784112089)：macOS 成功，Windows job `149979862892` 失败。文件名框再次读回准备目录，前台窗口设置成功，地址栏也送入了同一路径。日志接着是 `DIALOG_STILL_OPEN`。对话框没有关闭，项目没有加进去，页面是「从一个项目开始」。`create-task result=blocked`。没有启动夹具会话，关联和触发都没有点到。`GUI_ACCEPTANCE create=false link=false click=true trigger=false execution=false outcome=not-observed`。文件夹对话框没有被带到准备目录。
- 提交 `1cda27a` 的 run [48785778566](https://github.com/SophiaData/AgentTerm/actions/runs/48785778566)：回车直接关掉了对话框，项目仍是 Documents。
- 提交 `8dde892` 的 run [48788095897](https://github.com/SophiaData/AgentTerm/actions/runs/48788095897)：macOS 成功，Windows job `149993594598` 失败。地址栏显示 `D:\a\_temp\agentterm-gui-drive\project`，日志是 `NAVIGATED` 和 `DIALOG_CLOSED`。`project-path result=prepared-folder`。任务已保存。`save-workflow result=not-saved`，指针点击 HTTP 200，页面没有「Bot 工作流已保存」，也没有警告。关联和触发的点击都是 HTTP 200。刷新后的任务卡片是「计划已保存 · 未开始执行」，「执行 Agent 尚未开始」，「验收 Agent 尚未开始」。账本文件 `agentterm-main-task-ledger.log` 的阶段是 `reserved`，没有执行状态记录。`outcome=not-started`。这不是成功，也不是待核实。夹具不是 Claude Code。
- 提交 `1cda27a` 的 run [48785778566](https://github.com/SophiaData/AgentTerm/actions/runs/48785778566)：回车直接关掉了对话框，项目仍是 Documents。
- 提交 `1460cba` 与 `8dde892` 的 run [48788095897](https://github.com/SophiaData/AgentTerm/actions/runs/48788095897)：macOS 成功，Windows job `149993594598` 失败。地址栏显示 `D:\a\_temp\agentterm-gui-drive\project`，日志是 `NAVIGATED` 和 `DIALOG_CLOSED`。`project-path result=prepared-folder`。任务已保存。`save-workflow result=not-saved`，指针点击 HTTP 200，页面没有「Bot 工作流已保存」，也没有警告。关联和触发的点击都是 HTTP 200。刷新后的任务卡片是「计划已保存 · 未开始执行」，「执行 Agent 尚未开始」，「验收 Agent 尚未开始」。账本文件 `agentterm-main-task-ledger.log` 的阶段是 `reserved`，没有执行状态记录。`outcome=not-started`。这不是成功，也不是待核实。夹具不是 Claude Code。原因是受控执行只接受 `claude.exe`，`claude.cmd` 在写账本前被拒绝。
- 提交 `6eb0a23` 的 run [48789795818](https://github.com/SophiaData/AgentTerm/actions/runs/48789795818)：macOS 和 Windows 都成功。Windows job `149999693823` 编译了 `claude.exe` 放到 PATH 上。这是夹具，不是 Claude Code。文件夹地址是 `D:\a\_temp\agentterm-gui-drive\project`，`NAVIGATED` 后 `DIALOG_CLOSED`，`project-path result=prepared-folder`。任务已保存。保存工作流的指针点击是 HTTP 200，页面没有「Bot 工作流已保存」，也没有警告；任务文件里出现了 `"nodes"`，不是空的 workflow 键。关联和触发都是 HTTP 200。刷新后的任务卡片是「需要核实」，「执行 Agent 结果待核实」，摘要是 `结果待核实：Process(NonZero)`，「验收 Agent 尚未开始」。账本阶段依次出现 `reserved`、`running`、`recoveryRequired`，执行记录里有 `"state":"unknown"`。`outcome=recovery-required`，`model-success=false`。
- 提交 `c180e05` 把「Bot 工作流已保存」画到画布上。提交 `82f9fb5` 的 run [48794676044](https://github.com/SophiaData/AgentTerm/actions/runs/48794676044)，Windows job `150016577384`：`save-workflow result=saved`。这次任务文档里的工作流是 `{"nodes":[{"id":"worker","name":"执行 Bot","role":"Worker","cli":""},{"id":"reviewer","name":"审查 Bot","role":"Reviewer","cli":""}],"edges":[{"from":"worker","to":"reviewer"}],"mode":"serial"}`。事件摘要是「已记录工作流节点执行意图」，走的是已保存的图，不是无图时的固定两段路径。`worker` 的状态是 `unknown`，摘要 `结果待核实：Process(NonZero)`。`reviewer` 没有事件。卡片仍写「尚未生成证据闸门」。`outcome=recovery-required`，`model-success=false`。这是 `claude.exe` 夹具，不是 Claude Code。
- 提交 `e872be2` 的 run [49074148570](https://github.com/SophiaData/AgentTerm/actions/runs/49074148570)：macOS job `150954206397` 和 Windows job `150954206556` 都成功。界面添加了「汇总 Bot」，角色是自定义，并连到执行 Bot。保存后的图是 `{"nodes":[{"id":"worker","name":"执行 Bot","role":"Worker","cli":""},{"id":"reviewer","name":"审查 Bot","role":"Reviewer","cli":""},{"id":"bot-1797141646243","name":"汇总 Bot","role":"自定义","cli":""}],"edges":[{"from":"worker","to":"reviewer"},{"from":"bot-1797141646243","to":"worker"}],"mode":"serial"}`。节点记录：`汇总 Bot` 为 `unknown`，摘要 `结果待核实：Process(NonZero)`；执行 Bot 和审查 Bot 都是 `no-event`。卡片写着「工作流节点」和「尚未生成证据闸门」。`outcome=recovery-required`，`custom=true`，`model-success=false`。这是夹具，不是 Claude Code，也不是成功。
- 提交 `85fc161` 的 run [49075330046](https://github.com/SophiaData/AgentTerm/actions/runs/49075330046)：macOS 与 Windows 都成功。Windows job `150957913290`。保存的图是 `{"nodes":[{"id":"worker","name":"执行 Bot","role":"Worker","cli":""},{"id":"reviewer","name":"审查 Bot","role":"Reviewer","cli":""},{"id":"bot-1797142576010","name":"汇总 Bot","role":"自定义","cli":""}],"edges":[{"from":"worker","to":"reviewer"},{"from":"bot-1797142576010","to":"worker"}],"mode":"serial"}`。事件是 `worker=running:已记录工作流节点执行意图 | worker=reported:说明依据与限制；无法完成用 blocked，验收不通过用 fail | reviewer=running:已记录工作流节点执行意图 | reviewer=reported:说明依据与限制；无法完成用 blocked，验收不通过用 fail | bot-1797142576010=running:已记录工作流节点执行意图 | bot-1797142576010=reported:说明依据与限制；无法完成用 blocked，验收不通过用 fail`。节点行是 `worker(Worker)=reported`、`reviewer(Reviewer)=reported`、`bot-1797142576010(自定义)=reported`。`evidence-gate result=bound`。验收行是 `GUI_ACCEPTANCE create=true link=true click=true trigger=true execution=false outcome=not-observed terminal=false custom=true reported=true evidence=bound model-success=false`。夹具只是把提示里的报告原样交回并正常退出，不是 Claude Code，也不能算模型成功。退出码 1 的夹具仍保留为未知结果，那种情况不写证据闸门。
- 提交 `80be637` 的 run [49076605982](https://github.com/SophiaData/AgentTerm/actions/runs/49076605982)：macOS 与 Windows 都成功。Windows job `150961967585` 再次保存自定义三节点图，三个节点都是 `reported`，`evidence-gate result=bound`，验收行仍是 `execution=false`、`model-success=false`。审查退回没有出现在这次界面日志里。本机 `recorded_workflow_reviewer_fail_returns_work_without_evidence` 与界面测试确认退回不写证据闸门。
- 提交 `b2d3d0d` 的 run [49077273232](https://github.com/SophiaData/AgentTerm/actions/runs/49077273232)：macOS job `150964054387` 与 Windows job `150964054669` 都成功。三个节点仍是夹具回传的 `reported`，`evidence-gate result=bound`，`model-success=false`。这次驱动没有点击「查看本次记录」。
- 提交 `29c16db` 的 run [49078011355](https://github.com/SophiaData/AgentTerm/actions/runs/49078011355)：macOS job `150966390601` 与 Windows job `150966390858` 都成功。Windows 日志是 `GUI_STEP name=run-record result=opened detail=http=200 汇总 Bot 结果已提交 说明依据与限制；无法完成用 blocked，验收不通过用 fail 尝试 1:2:2 这次记录没有工具级步骤、耗时或费用。 返回任务`，`GUI_STEP name=run-return result=returned detail=http=200`，`GUI_STEP name=run-search result=filtered detail=http=200 summary=true reviewer=false`。保存的图含「汇总 Bot」，三个节点都是 `reported`，`evidence-gate result=bound`，`GUI_ACCEPTANCE ... run-record=true run-return=true run-search=true model-success=false`。这是夹具回传，不是模型成功，也还不是审查退回。
- 提交 `654c501` 的 run [49078705227](https://github.com/SophiaData/AgentTerm/actions/runs/49078705227)：macOS job `150968572364` 与 Windows job `150968572151` 都成功。保存的图仍含「汇总 Bot」。事件是 `worker=reported`，`reviewer=failed:验收不通过：依据不足，退回执行`，`bot-1797144966119=reported`。`GUI_STEP name=send-back result=returned detail=check=验收未通过，已退回 审查节点给出了不通过结论。任务仍占用执行位置，证据闸门不会通过。`，`gate=尚未生成证据闸门 审查退回不会生成通过的证据闸门。`。`evidence-gate result=absent`。验收行是 `execution=false outcome=failed terminal=true custom=true reported=true evidence=absent send-back=true run-record=true run-return=true run-search=true model-success=false`。审查结论是夹具按模式改写的，不是 Claude Code，也不是模型成功。
- 提交 `7402ae0` 的 run [49079444272](https://github.com/SophiaData/AgentTerm/actions/runs/49079444272)：macOS job `150970901195` 与 Windows job `150970901412` 都成功。审查仍是退回，`evidence-gate result=absent`，`model-success=false`。这次驱动没有保存留言。
- 提交 `4cc2d5c` 的 run [49080151069](https://github.com/SophiaData/AgentTerm/actions/runs/49080151069)：macOS job `150973092042` 与 Windows job `150973092185` 都成功。`GUI_STEP name=note-save result=saved detail=http=200/200 本地留言 只属于这项任务 这不是执行记录，也不会让证据闸门通过。 主 Agent 这条留言只属于当前任务 note-1`。刷新后 `GUI_STEP name=note-reload result=kept`，同一句仍在。`GUI_STEP name=note-gate result=absent detail=尚未生成证据闸门 审查退回不会生成通过的证据闸门。`。文件是 `notes=[{"id":"note-1","author":"主 Agent","body":"这条留言只属于当前任务"}] evidence=null`。验收行含 `note=true note-file=true note-gate=absent model-success=false`。留言没有写出证据闸门。
- 提交 `33b22cd` 的检查因后续提交被取消。提交 `8e648e1` 的 run [49080911636](https://github.com/SophiaData/AgentTerm/actions/runs/49080911636)：macOS job `150975583544` 与 Windows job `150975583331` 都成功。`GUI_STEP name=reply-save result=saved detail=http=200/200/200 ... 这条回复挂在同一条留言下 note-1-reply-1`。刷新后 `GUI_STEP name=reply-reload result=kept`。`GUI_STEP name=reply-gate result=absent detail=尚未生成证据闸门 审查退回不会生成通过的证据闸门。`。文件是 `notes=[{"id":"note-1","author":"主 Agent","body":"这条留言只属于当前任务","replies":[{"id":"note-1-reply-1","author":"主 Agent","body":"这条回复挂在同一条留言下"}]}] evidence=null`。验收行含 `reply=true reply-file=true reply-gate=absent model-success=false`。回复没有写出证据闸门。
- 提交 `5f5a33b` 的检查通过，那次驱动没有拖动节点。提交 `0db5a15` 的 run [49082069332](https://github.com/SophiaData/AgentTerm/actions/runs/49082069332)：macOS job `150979128085` 与 Windows job `150979127813` 都成功。`GUI_STEP name=drag-move result=moved detail=http=200 style=84px 194px`。保存后 `GUI_STEP name=drag-reload result=kept detail=style=84px 194px`。文件是 `node={"id":"bot-1797147275848","name":"汇总 Bot","role":"自定义","cli":"","x":84,"y":194} evidence=null`。`evidence-gate result=absent`。验收行含 `drag=true drag-reload=true drag-file=true model-success=false`。拖动没有写出证据闸门。
- 提交 `352b892` 的 run [49083092352](https://github.com/SophiaData/AgentTerm/actions/runs/49083092352) Windows 失败。任务文件按节点序号排列事件，不能当作执行顺序。macOS 成功。提交 `343aade` 的检查被这次提交取消，不是失败。
- 提交 `3077cf1` 的 run [49083766617](https://github.com/SophiaData/AgentTerm/actions/runs/49083766617)：macOS job `150984421751` 与 Windows job `150984421566` 都成功。`GUI_STEP name=add-side result=connected`。`GUI_STEP name=join-order result=waited detail=worker-start=已记录工作流节点执行意图，上游已报告：bot-1797148406072、bot-1797148406753 parents=bot-1797148406072,bot-1797148406753`。`evidence-gate result=absent`。验收行含 `join=true model-success=false`。这是一次一个节点，不是并行。上游未知时不启动汇合，仍只有本机测试 `recorded_workflow_unknown_branch_does_not_start_join`。
- 提交 `1706bfc` 的 Windows 检查失败：文件夹对话框停在 Documents。提交 `4d1c31f` 第二次导航已经看到准备目录，但确定按钮句柄过期，脚本非零退出。提交 `cedfa5c` 的 run [49087206427](https://github.com/SophiaData/AgentTerm/actions/runs/49087206427)：macOS job `150995367783` 与 Windows job `150995367991` 都成功。对话框日志含 `NAVIGATION_RETRY`、`NAVIGATED`、`ACCEPT_CLICKED`、`DIALOG_CLOSED`。`GUI_STEP name=watch-reload result=kept detail=http=200 任务留意 正在留意这项任务。留意不会启动执行，也不会生成证据闸门。 停止留意 gate=尚未生成证据闸门`。`GUI_STEP name=watch-file result=stored detail=watch={"watching":true} evidence=null`。验收行含 `watch=true watch-file=true join=true model-success=false`。留意不会启动执行。刷新后仍在，没有重启应用，所以这不是跨重启的后台监视。
- 提交 `87344f6` 的 run [49088259571](https://github.com/SophiaData/AgentTerm/actions/runs/49088259571)：macOS 成功，Windows job `150998710647` 失败。界面已经显示登记成功，但账本把摘要存成十六进制，驱动按原文查找所以 `queue-file result=missing`。提交 `f17304e` 的 run [49088990160](https://github.com/SophiaData/AgentTerm/actions/runs/49088990160)：macOS job `151000954528` 与 Windows job `151000954309` 都成功。`GUI_STEP name=queue-register result=queued detail=http=200/200 kept=true`。`GUI_STEP name=queue-file result=stored detail=queued-hex=true active=核对界面是否能保存任务 evidence=null`。当前任务目标还在，证据闸门没有通过。登记没有开始执行。
- 提交 `22892c6` 的 run [49089945762](https://github.com/SophiaData/AgentTerm/actions/runs/49089945762)：macOS job `151004041921` 与 Windows job `151004042114` 都成功。`GUI_STEP name=create-dispatch result=separate detail=创建与派发 创建：计划已保存。保存计划不会派发。 派发：已经离开未开始状态。这不是再创建一项任务。登记到队列不是派发。`。`queue-register result=queued`，`queue-file` 仍是 `queued-hex=true active=核对界面是否能保存任务 evidence=null`。验收行含 `dispatch=true queue=true model-success=false`。保存和登记都不是派发。
- 提交 `ae1291e` 的 run [49090818002](https://github.com/SophiaData/AgentTerm/actions/runs/49090818002)：macOS job `151006778135` 与 Windows job `151006777951` 都成功。`link-session result=clicked`，`trigger result=clicked`，都是 HTTP 200。事后卡片是 `GUI_STEP name=create-dispatch result=separate detail=创建与派发 创建 计划已保存。保存计划不会派发。 关联 已关联 Claude Code。关联不会派发。 派发 已经离开未开始状态。登记到队列不是派发。`。`queue-file` 仍是 `queued-hex=true active=核对界面是否能保存任务 evidence=null`。验收行含 `link=true trigger=true dispatch=true queue=true model-success=false`。关联和派发是点过的按钮，不是只有说明。
- 提交 `679c98b` 的 run [49091830949](https://github.com/SophiaData/AgentTerm/actions/runs/49091830949)：macOS job `151009966732` 与 Windows job `151009966980` 都成功。`GUI_STEP name=squad-form result=formed detail=http=200/200`。`GUI_STEP name=squad-file result=stored detail=squad={"name":"本机核对小队","members":["worker","reviewer","bot-1797153790384","bot-1797153791086"]} worker-start=已记录工作流节点执行意图，上游已报告：bot-1797153790384、bot-1797153791086，本机小队：本机核对小队 evidence=null`。验收行含 `squad=true join=true model-success=false`。这是本机一组节点，一次只执行一个，不是跨机器小队，也没有开始第二次执行。
- 提交 `00fe655` 的检查 run [49092614261](https://github.com/SophiaData/AgentTerm/actions/runs/49092614261) 被后续提交取消，不是失败。提交 `5b9258e` 的 run [49092920773](https://github.com/SophiaData/AgentTerm/actions/runs/49092920773)：macOS job `151013334433` 与 Windows job `151013334625` 都成功。`GUI_STEP name=automation-reload result=kept detail=http=200/200 暂停的自动化 已保存暂停自动化 暂停核对。不会自动执行，也没有因此派发。`。`GUI_STEP name=automation-file result=stored detail=automation={"scheduleId":"task-1797154521110-0","name":"暂停核对","enabled":false} schedule=C:\Users\runneradmin\AppData\Local\agentterm-scheduled-tasks.json enabled=false runs=empty evidence=null`。`evidence-gate result=absent`。验收行含 `automation=true automation-file=true squad=true model-success=false`。调度器里这条记录是暂停的，到期也不会跑。有图执行记录仍然没有工具级步骤，界面没有补造耗时或费用。
- 提交 `f8a48a6` 的 run [49093960493](https://github.com/SophiaData/AgentTerm/actions/runs/49093960493)：macOS job `151016560032` 与 Windows job `151016559678` 都成功。`GUI_STEP name=automation-reload result=kept detail=http=200/200 暂停的自动化 已保存暂停自动化 暂停核对。不会自动执行，也没有因此派发。 触发：每 1 小时。执行者：Claude Code。项目：D:\a\_temp\agentterm-gui-drive\project。还没有运行记录。`。`GUI_STEP name=automation-file result=stored detail=automation={"scheduleId":"task-1797155180423-0","name":"暂停核对","enabled":false} schedule=C:\Users\runneradmin\AppData\Local\agentterm-scheduled-tasks.json enabled=false runs=empty evidence=null`。`evidence-gate result=absent`。验收行含 `automation=true automation-file=true model-success=false`。间隔、执行者和空的运行历史来自已保存的调度记录。没有下次运行时间，也没有工具级步骤。
- 提交 `f017c71` 的 run [49094650335](https://github.com/SophiaData/AgentTerm/actions/runs/49094650335) macOS 与 Windows 都成功，只是记下上一轮界面结果。提交 `3b4a996` 的 run [49095191375](https://github.com/SophiaData/AgentTerm/actions/runs/49095191375)：macOS 成功，Windows job `151020473372` 失败。界面已经是 `automation-run result=recorded`，输出 `fixture-cli: session holder, not Claude Code`，但调度文件按行追加，最早一行仍是空的 `runs`，文件检查读到了那一行。提交 `da76826` 的 run [49096001617](https://github.com/SophiaData/AgentTerm/actions/runs/49096001617)：macOS job `151023009035` 与 Windows job `151023008862` 都成功。`GUI_STEP name=automation-run result=recorded detail=http=200 暂停的自动化 已保存暂停自动化 暂停核对。不会自动执行，也没有因此派发。 触发：每 1 小时。执行者：Claude Code。项目：D:\a\_temp\agentterm-gui-drive\project。 已有运行记录。状态：成功。退出码：0。输出：fixture-cli: session holder, not Claude Code。定时仍是关闭的。`。`GUI_STEP name=automation-file result=stored detail=automation={"scheduleId":"task-1797156525732-0","name":"暂停核对","enabled":false} schedule=C:\Users\runneradmin\AppData\Local\agentterm-scheduled-tasks.json enabled=true run={"startedAtMs":1797156526343,"finishedAtMs":1797156551388,"status":"成功","exitCode":0,"output":"fixture-cli: session holder, not Claude Code"} evidence=null`。这里的 `enabled=true` 是脚本把「确认仍为关闭」打成了布尔值，任务对象本身是 `"enabled":false`。`evidence-gate result=absent`。验收行含 `automation-run=true model-success=false`。状态「成功」只表示夹具进程退出码是 0。这不是 Claude，也不是自定义图再次执行。定时没有打开，到点不会再跑。
- 提交 `944aa94` 的检查 run [49096811866](https://github.com/SophiaData/AgentTerm/actions/runs/49096811866) 被后续提交取消，不是失败。提交 `1677768` 的 run [49097073857](https://github.com/SophiaData/AgentTerm/actions/runs/49097073857)：macOS job `151026471344` 与 Windows job `151026471073` 都成功。`GUI_STEP name=run-record result=opened detail=http=200 汇总 Bot 结果已提交 说明依据与限制；无法完成用 blocked，验收不通过用 fail 尝试 1:2:2 启动进程：\\?\D:\a\AgentTerm\AgentTerm\scripts\ci-fixture-cli\claude.exe。进程号 4084。启动标记：134416307932165633。 这次记录没有工具级步骤、耗时或费用。 返回任务`。`GUI_STEP name=run-process result=stored detail=identity={"pid":4084,"executable":"\\\\?\\D:\\a\\AgentTerm\\AgentTerm\\scripts\\ci-fixture-cli\\claude.exe","startToken":"134416307932165633"} evidence=null`。`evidence-gate result=absent`。验收行含 `run-record=true run-process=true model-success=false`。进程号和路径来自启动事件里已有的进程身份。没有补造工具步骤、耗时或费用。程序仍是夹具，不是 Claude Code。
- 提交 `a6e3274` 的检查 run [49097921748](https://github.com/SophiaData/AgentTerm/actions/runs/49097921748) 被后续提交取消，不是失败。提交 `09527cd` 的 run [49098103084](https://github.com/SophiaData/AgentTerm/actions/runs/49098103084)：macOS job `151029780618` 与 Windows job `151029780349` 都成功。`GUI_STEP name=run-record result=opened detail=http=200 汇总 Bot 结果已提交 说明依据与限制；无法完成用 blocked，验收不通过用 fail 尝试 1:2:2 启动进程：\\?\D:\a\AgentTerm\AgentTerm\scripts\ci-fixture-cli\claude.exe。进程号 7376。启动标记：134416314779847588。 停止记录：没有请求停止。已确认退出。原因：进程正常退出，工作流节点完成。 这次记录没有工具级步骤、耗时或费用。 返回任务`。`GUI_STEP name=run-stop result=stored detail=stop={"requested":false,"confirmed":true,"reason":"进程正常退出，工作流节点完成"} evidence=null`。`evidence-gate result=absent`。验收行含 `run-stop=true run-process=true model-success=false`。停止三项都来自结果事件里已有的记录。没有补造工具步骤、耗时或费用。
- 提交 `8565896` 的检查 run [49098887093](https://github.com/SophiaData/AgentTerm/actions/runs/49098887093) 被后续提交取消，不是失败。提交 `f45226a` 的 run [49099084267](https://github.com/SophiaData/AgentTerm/actions/runs/49099084267)：macOS job `151032910684` 成功，Windows job `151032910994` 失败。`add-project result=dialog-not-completed`，对话框脚本在 35 秒时没有留下日志，任务没有保存。提交 `414b3c8` 的 run [49100501222](https://github.com/SophiaData/AgentTerm/actions/runs/49100501222)：macOS job `151037264418` 与 Windows job `151037264655` 都成功。`GUI_STEP name=add-project result=dialog-completed`，日志含 `NAVIGATION_RETRY`、`NAVIGATED`、`ACCEPT_CLICKED`、`DIALOG_CLOSED`。`GUI_STEP name=watch-reload result=kept detail=http=200 任务留意 正在留意这项任务。留意不会启动执行，也不会生成证据闸门。 停止留意 gate=尚未生成证据闸门`。`GUI_STEP name=watch-restart result=kept detail=session=775c24308d5035355d85c4fbd740572f http=200 任务留意 正在留意这项任务。留意不会启动执行，也不会生成证据闸门。 停止留意 gate=尚未生成证据闸门`。`watch-file result=stored detail=watch={"watching":true} evidence=null`。`evidence-gate result=absent`。验收行含 `watch=true watch-restart=true watch-file=true model-success=false`。这是关掉窗口再打开后，已保存的留意还在。它没有启动执行，也不是后台监视进程。
- 提交 `0547c4c` 的检查 run [49101288876](https://github.com/SophiaData/AgentTerm/actions/runs/49101288876) 被后续提交取消，不是失败。提交 `7dab729` 的 run [49101640119](https://github.com/SophiaData/AgentTerm/actions/runs/49101640119)：macOS job `151040902934` 与 Windows job `151040903148` 都成功。`GUI_STEP name=artifact-save result=stored detail=http=200/200 交付文件 1 个版本 界面核对记录v1 查看内容 check.md 版本校验信息 添加交付文件`。`GUI_STEP name=artifact-open result=opened detail=http=200 已核对版本的内容 这条交付只属于当前任务`。`GUI_STEP name=artifact-file result=stored detail=artifact={"id":"6c53736655c778d8c3165b32483380592c0d99e13a5f92a4d466810acf2be06a","relativePath":"check.md","sha256":"c55fddf9402310959a58dd84c3d785158867b9a1a32cf33bdebafeb9a0116ada","bytes":34,"version":1,"label":"界面核对记录"} evidence=null`。`evidence-gate result=absent`。验收行含 `artifact=true artifact-open=true artifact-file=true model-success=false`。内容、字节数和哈希来自项目里那份已有文本。没有补造工具步骤、耗时或费用。
- 提交 `00e082a` 的检查 run [49102441910](https://github.com/SophiaData/AgentTerm/actions/runs/49102441910) 被后续提交取消，不是失败。提交 `5d3ba76` 的 run [49102671619](https://github.com/SophiaData/AgentTerm/actions/runs/49102671619)：macOS job `151044244832` 与 Windows job `151044245082` 都成功。`GUI_STEP name=resume-task result=returned detail=http=200 ... gate=尚未生成证据闸门 审查退回不会生成通过的证据闸门。`。这一步只有在卡片含有「已接回任务」和「未开始执行」时才记为 returned；日志摘录从窗口标题开始，截断后没有把这两句留在输出里。`GUI_STEP name=resume-file result=stored detail=recoveredReserved=true`。`evidence-gate result=absent`。验收行含 `resume=true resume-file=true model-success=false`。接回没有再点派发。没有补造工具步骤、耗时或费用。
- 提交 `6105e6d` 的 run [49110187452](https://github.com/SophiaData/AgentTerm/actions/runs/49110187452)：macOS job `151067911675` 与 Windows job `151067911874` 都成功。`GUI_STEP name=resume-task result=returned detail=http=200 已接回任务 · 未开始执行 project 负责人 · 主 Agent 已关联  gate=尚未生成证据闸门 审查退回不会生成通过的证据闸门。`。`GUI_STEP name=revise-plan result=stored detail=http=200/200 当前任务 修订后的目标只留在这项任务 已接回任务 · 未开始执行`。`GUI_STEP name=revise-file result=stored detail=goal=修订后的目标只留在这项任务 scope=修订范围不派发 evidence=null`。`GUI_STEP name=watch-restart result=missing`，重新打开后的窗口是「Bot 工作流 把任务交给两个 Bot 顺序完成」，没有再次看到留意。验收行含 `resume=true revise=true revise-file=true watch-restart=false model-success=false`。修订没有派发。没有补造工具步骤、耗时或费用。这次成功把重新打开从退出条件里拿掉了，不能当作关掉再打开已修好。提交 `ceb9c71` 的 run [49111475366](https://github.com/SophiaData/AgentTerm/actions/runs/49111475366)：macOS job `151072043350` 成功，Windows job `151072043708` 失败。`GUI_STEP name=watch-restart result=missing detail=session=83663a9641f8924dea86346af0b0f946 http=0 unloaded=... Bot 工作流 把任务交给两个 Bot 顺序完成 ...`。结束隐藏进程后，新窗口仍然没有加载修订后的目标。同一轮 `resume-task` 和 `revise-plan` 仍留下「已接回任务 · 未开始执行」和「修订后的目标只留在这项任务」。重新读取允许目标和范围变化。末尾截断仍整份拒绝，排队提升不能越过损坏的任务文档。提交 `ef4f4b7` 的 run [49113438760](https://github.com/SophiaData/AgentTerm/actions/runs/49113438760)：macOS job `151078238499` 与 Windows job `151078238128` 都成功。Windows 库测试 `ok. 295 passed; 0 failed`。`GUI_STEP name=watch-reload result=kept detail=http=200 任务留意 正在留意这项任务。留意不会启动执行，也不会生成证据闸门。`。`GUI_STEP name=resume-task result=returned detail=http=200 已接回任务 · 未开始执行 ... gate=尚未生成证据闸门`。`GUI_STEP name=revise-plan result=stored` 含「修订后的目标只留在这项任务」和「已接回任务 · 未开始执行」。`GUI_STEP name=revise-file result=stored detail=goal=修订后的目标只留在这项任务 scope=修订范围不派发 evidence=null`。`GUI_STEP name=watch-file result=stored detail=watch={"watching":true} evidence=null`。`GUI_STEP name=watch-restart result=kept detail=session=7627cab0711b636536af2204bbbc32d1 http=200 任务留意 正在留意这项任务。留意不会启动执行，也不会生成证据闸门。 停止留意 gate=尚未生成证据闸门`。验收行含 `watch-restart=true revise=true model-success=false`。这不是模型成功。执行记录仍没有工具级步骤、耗时或费用。库测试 `a_due_task_is_not_started_when_the_primary_task_is_executing` 先按 Hold 保持到点槽不动，再在主任务执行中记为「未启动」、退出码为空、定时仍开启，并且不会再次记下同一次。没有账本路径时决定是运行；账本内容损坏时决定是 Hold，不写成「主任务还在执行」。`80340f7` 的检查 [49115043414](https://github.com/SophiaData/AgentTerm/actions/runs/49115043414) 在质量检查里失败：`method consider_due is never used`、`method schedule_must_wait is never used`，`could not compile agentterm (lib)`，`check 8 returned 101`。这两个方法已删除，测试改走仍在使用的 `apply_due_action` 和 `schedule_decision`。Windows 界面这次没有碰上执行中的重叠。
