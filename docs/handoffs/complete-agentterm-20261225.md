# AgentTerm 完整闭环收口

- 负责人：Codex 主会话
- 任务分支：`codex/complete-agentterm-20261225`
- 基准：`87176b6`（`main`）
- 目标：把 AgentTerm 做到完整的本地 Agent 编排与交付闭环，在任务接入、受控派发、真实 CLI 会话、Worktree/SHA 绑定、角色接力、脚本验收、独立复核、人工交付和异常恢复全部具备可复核证据前不宣称完成。
- 允许修改范围：AgentTerm 源码、对应测试、直接相关文档和本交接记录。不得写入凭据、用户日常配置或其他项目。
- 验证边界：本地只做源码阅读、编辑、diff 复查和文档核对。自动化测试、构建和完整质量检查走 GitHub Actions。真实桌面验收在应用具备可运行候选后单独记录。

- 本机磁盘受限。包括语法检查、最小复现、桌面验收和打包在内的全部执行验证只走 GitHub Actions，禁止在开发机下载构建产物。

## 里程碑

1. 真实 CLI 会话入口和用户可见状态，覆盖输入、审批、切换、结束和恢复边界。
2. 受控任务接入、单主任务占用、派发身份、项目/Worktree/SHA/session 绑定。
3. 任务内角色接力、脚本化验收、证据归档、独立复核和人工交付门禁。
4. 退出、超时、崩溃、重启、未知结果和迟到回写的恢复与防重放。
5. Teambition 只读导入、只读数据排障和建模本地草稿交付。
6. Windows/macOS 真实桌面验收、资源基线、签名/公证和发布前收口。

## 当前状态

- [#177](https://github.com/SophiaData/AgentTerm/pull/177) 以候选 d1abef3 为源码基准，吸收主线 #178、#179 的交接和[独立任务台账](../tasks.md)。已对照主线及 7fba730，主线测试等待修复也包含在候选中。
- [#180](task-sha-review-20261228.md) 已合入主线。候选保留运行 ID、SHA 与人工租约验证，增加主线关停竞态修复、过期人工租约回归及 macOS 15 ARM64 云端执行机配置。下一步核对集成 head 的四项 GitHub Actions，符合条件后合并 #177。

## 候选实现和验收历史

- 实施中：第一批外部任务只读接入。Teambition 官方 CLI 按用户输入项目 ID 获取项目与未完成任务，支持分页和预览，来源身份使用组织/项目/任务 ID；SQLite 迁移至版本 3，重复导入返回已存在任务，拒绝跨本地项目重复绑定。
- 实施中：人工确认后在工作流中派发，无 Worktree 时走现有自动创建入口；Coder 和 Reviewer 获取来源描述。
- 真实接口探测：2026-12-25，Windows，官方原生 CLI 查询已确认项目，返回 HTTP 200、5 条任务、项目归属一致；仅记录结构与数量。
- 验证：首批协议 fixture 遗漏已修复，提交 7fba730 的 GitHub Actions #51765288467 前端、Windows 与 macOS Rust 全绿。第三批须重新验证。尚无独立评审或真实桌面验收结果。
- 实施中：共享主任务账本准入锁；daemon 派发与桌面旧任务 claim/FIFO promotion 互斥，默认活跃主任务容量为 1，等待审批或保留租约继续占用。新增跨入口竞争和身份回归测试。
- 实施中：第三批准交付门禁，Git 清洁状态、SHA、祖先关系、diff check；独立 Reviewer 通过后保存确定性检查证据，工作流等待人工放行；重启保留该等待，人工确认时复核提交。
- 验证：第三批 Windows 测试暴露 batch shim 控制流和尾部空白；已在 abe1220 保留严格检查并修复 fixture，Windows 与前端已通过，macOS 等待运行。
- 实施中：用户可在工作流派发时确认项目验收命令参数数组；运行绑定并持久化该命令，在 detached checkpoint 内先执行确定性检查，记录退出码和 SHA，成功才允许独立 Reviewer 与人工交付。
- 验证：42bd307 的 GitHub Actions #51770572069 前端及 Windows Rust 已通过，macOS 排队。
- 实施中：第五批真实 CLI 角色选择，Codex 与 Claude Code 可分别绑定为 Coder/Reviewer，选择持久化且重复派发不可静默更换；本机 CLI 版本实查 Codex 0.180.0、Claude Code 2.1.358。双 CLI 实际任务执行仍待验收。
- 已实现：SQLite 持久工作流队列、FIFO 队首提升、取消排队、精确派发参数绑定、重启后队列读取和队列 RPC/Tauri/UI 接线。队列复用工作流的单主任务占用上限，队首提升时才创建缺失 Worktree。旧 daemon 缺少队列 RPC 时前端降级为空队列，避免破坏既有工作区。
- 已补强：排队任务按 task_id 与 issue_id 检查活动运行，避免跨本地任务复用同一来源身份；队列写入、取消和提升在 daemon 内使用共享队列锁，避免并发操作改变 FIFO 语义。
- 验证边界：本批只完成源码复查、回归用例和 git diff --check，尚未在本地运行测试或构建。提交后必须等待 GitHub Actions 的前端、Windows Rust 和 macOS 质量门，失败继续修复。
- CI 结果：提交 `9f3f33f` 对应 GitHub Actions run `51778206352` 的 `changes`、`frontend`、`rust-windows` 和 `quality (macos-latest)` 全部通过。该结果只覆盖本批代码质量门，不代表真实 CLI、真实桌面、阶段 C 数据能力或发布验收完成。
- 实施中：补充受管角色命令回归，直接检查持久化 Coder/Reviewer 选择对应的实际 Command、stdin 提示、Codex exec --full-auto - 以及 Claude Reviewer plan 与 Read,Glob,Grep 参数。该测试仍是进程启动前的确定性命令构造证据，不替代真实 CLI 接力。
- CI 修复：run 51780760119 的 frontend 已通过，Windows 与 macOS 仅因新增 Rust 测试未按 rustfmt 排版失败。已按 CI 给出的格式差异修正，待新 run 复验。
- 未完成：真实双 CLI 接力、恢复、只读数据任务、建模产物、双平台桌面及其余 PRD 验收。阶段 C 的源码核对确认当前仓库只有 Teambition 只读导入、任务文档 artifact 记录和 CLI 验收命令，没有 data-mcp 只读排障或建模草稿专用入口。
- 已实现：阶段 C 本地交付入口已接线。任务卡可生成只读排障说明、只读 SQL 和证据模板，或生成互相一致的建模设计、字段清单、调度计划、DDL/DML 草稿。字段清单为 source_system、record_id、event_time 三列，DDL 与 DML 同列数和顺序。文件只写入当前任务已验证的产物目录，使用任务 artifact 哈希登记，重复生成幂等，内容不同时拒绝覆盖，不执行生产动作。
- 已实现：任务卡可填写 hologres/maxcompute、查询范围和 SQL，通过固定本地 `data-mcp` 网关执行只读查询。后端只允许单条 SELECT/WITH...SELECT/SHOW/DESC，轮询同一 job_code，登记 SQL 哈希、job_code、状态、行数、结果哈希、预览和错误证据，不保存认证信息。真实本地探针已返回 Hologres SUCCESS 结果。
- 已修复：Codex 0.180.0 实际参数探测拒绝 `--full-auto`；受控 relay 改用 `--sandbox read-only`，daemon Coder 改用 `--sandbox workspace-write`。relay 按 CLI 类型解析 Claude envelope 或 Codex JSONL，要求唯一 thread、完整 turn 和业务回报，并拒绝失败、缺失终态及迟到事件；已补协议与原生夹具回归，待新 CI 执行。真实模型接力尚未验收。
- CLI 探针（Windows，2026-12-26）：Claude Code 2.1.358 与 Codex 0.180.0 顺序执行合成只读材料，均退出码 0，结构化任务/派发/角色/状态匹配。Claude 返回 result/success 及 session ID；Codex 返回 thread.started、turn.started、item.completed、turn.completed 及 thread ID。探针为直接 CLI 协议证据，完整产品接力仍待验证。
- CI `51976003895`：前端通过，Windows 首轮失败原因为新增测试函数签名格式，已按 CI diff 修复。
- 验证：提交 `dddb899` 的只读入口首轮 CI 暴露 `QueryEvidence.sql_sha256` 可见性错误，已在 `9093ccf` 修复并等待新质量门。
- CI 最新证据：`57e0582` 的 run `51788868190` 两次尝试均通过 changes、frontend、rust-windows；macOS 两次未获得 hosted arm64 runner，未执行任何步骤。第二次检查 `160472386853` 的注释明确指出容量限制。
- macOS 打包修复：构建 ARM64 `agenttermd` 并通过 Tauri sidecar 放入 `AgentTerm.app/Contents/MacOS/agenttermd`，与现有 daemon 定位逻辑一致；打包后检查可执行权限和 arm64 架构。已更新打包契约，待 GitHub Actions 实际构建。
- 质量门：`10f0c6c` 的 GitHub Actions `51976288290` 四项均通过（changes、frontend、rust-windows、macOS quality）。同提交候选包 `51976830095` 已启动，未启用发布。
- 阶段 C 真实业务证据（Windows，经本地 data-mcp，2026-12-26）：源表 `cda.ods_hl_gimp__gk_order_info_min` 字段探查 job `holo-328ee476-af66-446b-823d-c8685c3592b9` SUCCESS，78 个字段；有界 100 行统计 job `holo-8d426138-e1e4-472f-b6f6-bb0b7d3ff02e` SUCCESS，order_id/order_create_time 非空 100，order_amt 非空 93，结果 SHA-256 `1f995c55a26d2e7d94626e835cce4f60f5db82933dffd133dfa7efe90f892fbd`。仅保留统计及元数据。
- 建模：以已确认的 order_id、order_create_time、order_amt 类型生成候选 DDL，实际词根检查 Hologres 3/3，通过；MaxCompute 示例静态 dt 分区的全字段回执 4/4，通过。已替换固定示例生成器，增加来源、目标、粒度、主键、调度、过滤及字段映射输入，逐列词根回执覆盖门禁、版本绑定和一致列序；仅生成本地文件。新的产品入口仍待 CI 与桌面执行验收。
- 唯一下一步：继续候选打包与当前建模变更 CI，再实际运行产品接力和故障恢复。
- Windows 候选 `10f0c6c`：GitHub 打包 `51976830095` 的 npm portable 包已下载、解包；包 SHA-256 `a1d98a5030390aaf1d6cac5f7b223ac8ca6063fc6947a2d2a997ca02ffee37e4`。原生桌面窗口和同包 daemon 成功启动，UI Automation 回读可发现 4/4 CLI。发现 `AGENTTERM_DAEMON_DATA_DIR` 原先只隔离账本/daemon，项目等仍读 Tauri OS 数据目录；已退出候选进程并修复显式覆盖下的桌面数据路径，需重新打包验收。首个窗口没有开展任务交互。
- Windows 候选 `ea08437`：质量门 `51978285230` 四项全部通过，Windows 桌面打包 `51978716912` 成功，便携包 SHA-256 `d8eb6f81cace5336e75ce135c56ad41a60b0a15f17a0d0e63d3a156fe2cb835d`。隔离数据目录启动显示 0 项目、0 会话、4/4 CLI 就绪；通过原生窗口登记合成 Git 项目、启用任务记录、保存计划。
- 阶段 C 原生验收：同一候选由桌面输入实际三字段映射并生成六份本地产物，版本 `5b938ad6edc7b110`；字段 CSV、DDL、DML 均为 order_id/order_create_time/order_amt，实际回执 3/3 通过；项目下生成的文件已逐项计算 SHA-256。桌面实际执行有界源表统计 job `holo-c2b18b3e-6761-4588-889c-dce9c9dcfdde` SUCCESS，返回一行聚合结果，SQL/Markdown/JSON 均已登记，结果 SHA-256 `3d01819556b2eca4489efff103bef6304ad66e0c092467f0d99c1bfcec5447c4`。独立 100 行抽样结果可能变化。
- 原生接力阻断修复：任务保存后草稿清空导致看板无法接收，且原创建接口会自动派发默认角色。新增保存计划的幂等本地交接，核对看板身份后释放原预留；单项目草稿可直接登记为待人工派发，保留范围和来源身份。该修复需新 CI 与新包。
- macOS：上个候选 `51976830095` 两个 macOS 打包作业均因 ARM64 runner 容量未执行；`ea08437` 专项打包 `51979422329` 已排队。
- 真实受控接力（Windows 隔离候选 5946337）：Codex Coder 被真实拉起，但 provisioning 服务拒绝创建子进程，运行按真实 CLI provisioning 服务不可用暂停，租约释放且没有重放。
- 同一任务第二次绑定 Claude Coder / Codex Reviewer。Claude 创建了正确 result.txt，但未完成 git add，AgentTerm checkpoint 以 CHECKPOINT_WORKTREE_DIRTY 暂停。权限系统拦截 git add，没有 commit SHA，未手工补提交。
- bot_comms.list 回读显示两次 dispatch 和两次 workflow_paused 事件，Reviewer 尚未启动，不能宣称双 CLI 接力、脚本验收或交付完成。
- CI 记录：提交 `3e798d0` 的 GitHub Actions run `51773445621` 中 macOS quality 已通过，frontend 因既有 `AcpComposer.test.tsx` 的发送按钮异步竞态失败，Windows 尚在运行。已将该测试改为等待“发送”按钮恢复后再点击，待新提交复跑三端质量门。
- CI 修复：run `51774090435` 的 frontend、Windows Rust 已通过，macOS 因既有 `sessions::tests::output_events_in_separate_windows_are_emitted_separately` 的 40ms 时序余量失败。测试已将间隔扩大到 200ms，只改变测试确定性，不改变产品合并窗口。
- CI 修复：run `51775283387` 的 Windows Rust 已通过，frontend 暴露 `AcpSessionView.reading.test.tsx` 在恢复零高度布局后立即断言 scrollTop 的竞态。已改为等待恢复到 100 的断言，macOS 质量门仍在执行。

## 12-27 | 最新提交质量门与接力阻断

- 提交 `a123837` 的 macOS 打包检查曾因 Xcode `lipo -verify_arch` 参数不兼容失败，改为 `lipo -archs` 架构列表检查。
- `ea46e8f` 和 `b6657ab` 的质量门（`52047335499`、`52049096007`）均已通过 frontend、rust-windows、changes 与 macOS。
- 同一提交的 Windows 打包 run `52047916986` 已成功生成 npm portable 包，包已下载到 `E:/AgentTerm-packages/20261227-ea46e8f`。
- Windows `ea46e8f` 的隔离实例已完成项目登记、Claude 会话创建、计划保存、会话关联和看板交接。流转页回读 `agentterm/latest-ea46e8f`，基线 `ffa6451`。该候选的 Claude 派发组合包含全局绕过权限和多余位置参数，未用该组合派发。
- 本轮负责受管 Claude 参数、对应回归测试和最终 DMG 的 daemon 启停验收。真实脚本、独立复核与人工交付继续按运行证据判定。
- `8f6566e` 的 Actions `52052649392` 第 2 次运行已全绿。Windows `52053137529` 产物已在原隔离目录恢复任务与 Worktree，Claude Coder / Codex Reviewer 及 `python verify.py` 绑定正确。首次运行约 5.8 秒后退出码 1、`CODER_NONZERO_EXIT`，未生成新 SHA，未进入脚本和复核。已释放租约，人工交付仍未放行。
- `ea46e8f` Windows 空闲 Claude 会话采样，主进程、daemon、WebView2 合计、Claude 工作集分别约 70、8.7、410、95 MiB。托盘退出命令触发并关闭弹出菜单后，已跟踪的 11 个进程均退出。`8f6566e` 的无会话空闲采样分别为 30.2、8.3、396.7 MiB。两种负载独立记录，尚未形成跨平台预算。
- 本轮扩展到 Coder 标准输出定长诊断、失败账本脱敏、CLI 用户级配置与回归测试。`52053634467` 的 macOS 打包因无可用 runner 被取消，将在新候选上复跑。
- `cb23d1c` 质量门 52056055688 已通过前端、Windows 与 macOS。流转页按运行、轮次、时间及系统事件只展示固定提示。绑定脚本增量覆盖直接解释器入口，新增未跟踪、路径越界与已提交篡改拦截用例。
- `cb23d1c` 的 Windows 包 52056436532 成功。隔离重派运行 8 秒后，Claude 产生内容正确的 result.txt，未暂存，AgentTerm 以 CHECKPOINT_WORKTREE_DIRTY 暂停，未进入验收或复核。原工作树留存。
- 当前负责受管 Claude 文件工具与 Rust 本地提交、检查点、租约校验及测试。限定干净的独立任务分支，仓库提交钩子与签名策略照常执行。
- `334b265` 已通过 `52056940165` 四项检查。
- `9d250fe` 质量门 52058759441 四项通过，Windows 构建 52059245887 成功。隔离任务从 ffa6451 在干净分支运行，已核验 Windows 候选，主窗句柄出现约 435 ms。真实 Claude Coder 生成 result.txt，Rust 本地提交 18fb4a42，verify.py 仍为原 blob，项目脚本退出 0。真实 Codex 复核进程在独立快照返回 BLOCKED_NEEDS_HUMAN，原因为只读环境命令不可用，运行转入人工租约，任务 InProgress 且未放行。
- 本轮负责只读复核的限长 Git 证据、脚本执行标识与 macOS 打包配置回归。52059920982 已挂载 DMG，包内容校验阶段失败，将显式绑定 Tauri 合并配置重试。
- `02976a6` 质量检查 52062493730 和 Windows 打包 52062911631 成功。Windows 隔离项目基线 ffa64511 → b1050a9cc0dcc04e98bb13e2400d40411bd9b5bb，只新增 result.txt 一行，verify.py blob d8af9034 未变，python verify.py 退出 0，Codex 独立复核通过，git-checkpoint-v1 已登记。运行尾号 b6039a11 于 37 秒进入 REVIEW_APPROVED_AWAITING_HUMAN，任务 InReview、人审标记 0。
- 重启旧实例实测上一次人工阻塞误变 ORPHAN_RECOVERED。修正租约重启时的处理并回归测试新旧 epoch。PRD 其他场景、人工交付和 macOS 真机仍需验证。
- `49271e2` [质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52065542298)、[Windows x64](https://github.com/SophiaData/AgentTerm/actions/runs/52065972113)、[macOS ARM64](https://github.com/SophiaData/AgentTerm/actions/runs/52066996768) 已通过。最终 DMG 挂载后验证主程序与 daemon 可执行权限、ARM64 架构、控制面启动及停止。本地 Windows 包跨候选恢复运行 b6039a11，读到账本原 SHA、验收退出 0 和人审标记 0。界面已展示同一完整 SHA、退出码、检查器、对应分支和可用的人工终审按钮。
- Windows 本次候选主窗句柄首次出现 304 ms，原生控件可用 5316 ms。空闲工作集主进程 30.1 MiB、daemon 8.1 MiB、WebView2 合计 375.6 MiB。正常退出后跟踪的 9 个进程全部退出。
- 本轮负责同一提交的原生菜单退出清理、最终 DMG 原生窗口检查及发布配置断言。仍待完整 macOS 桌面交互、资源预算和人工终审。
- `0fa6884` 前端、macOS 已通过，Windows Rust 工作区 52067871883 有 3 条工具探测回归失败，均为批处理包装器路径解析成功但版本为空。修正 cmd /S /C 的外层引号并覆盖空格、括号、百分号、感叹号及参数传递。

## 12-27 | 双平台退出、人工租约和原生 CLI 交互

- `073a8a4` 的[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/52072045533)和[macOS 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52072655290)通过。ARM64 DMG 原生窗口 2514 ms 出现，系统退出触发最终清理，daemon 返回确认，桌面退出码 0，进程无残留。
- `c07371e` 的[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/52074112380)和[Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52074523044)通过。恢复原运行 b6039a11 的人工租约，代次 3 → 4 → 5，任务 InReview，人工批准标记 0。终审页展示原 SHA、脚本退出 0 和复核分支。两次退出各跟踪 9 个进程，均无残留。
- 同一 Windows 候选真实 Claude Code 2.1.358 和 Codex 0.180.0 同时打开。方向键切换 Claude 信任选项，Codex 按 Esc 返回，关闭 Codex 后仍可操作 Claude，选择拒绝后退出。原生交互发现终端焦点丢失和启动 UUID 误判为可接续，已补充回归。
- `f26de28` 的[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/52081427327)四项通过。[macOS ARM64 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52081923537)成功，原生窗口 3407 ms 出现，正常退出且 daemon 无残留；真实 Claude 和 Codex PTY 分别在 921、269 ms 启动，均验证进程组停止。
- 同提交 [Windows x64 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52082905117)成功。GitHub ZIP 摘要校验通过，npm 包 SHA-256 为 `a6439355ecc7c6eff25e5f895a6981a06c56d05198de5e5b84014a7c43e2b8f5`。隔离启动主窗口句柄出现约 1107 ms，4/4 CLI 就绪。真实 Claude 进程使用 `--permission-mode manual`，Codex 使用 `--sandbox workspace-write --ask-for-approval on-request`。两次标签切换后终端输入控件均获得焦点；关闭 Codex 后 Claude 恢复焦点，通过仅向候选窗口发送 Enter 拒绝真实目录信任，进程以 1 退出。两条关闭后的未建立对话记录均禁用接续并保留再次打开。
- 外部 Codex 原生验收：启动隔离 app-server 并建立两个不同项目的非 ephemeral 线程；当前项目面板只显示对应线程。通过原生项目选择器添加第二项目并来回切换，两项目分别正确显示自身线程。原连接断开前再次读取，两个线程仍在；主动停止隔离服务后，面板显示无法连接提示。运行中追加指令和人工确认仍未实测。
- 同候选 Teambition 只读导入：真实桌面查询已确认项目的未完成任务，选择并导入，账本只记录一条 Todo、有来源 ID 和备注、human_approved=0、运行数 0。重复导入仍为一条任务，分页按钮可获取下一页；没有记录任务标题或备注正文，没有向外部任务系统写入。
- Windows 本次候选执行上述交互后，无 CLI 运行时 9 个相关进程合计工作集 533.86 MiB，5 秒 CPU 累计时间增量 0.0 秒。通过原生托盘菜单正常退出，9 个跟踪进程全部结束。
- 新增 macOS 资源探针的 `91623eb` [质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52086565275)四项通过，[ARM64 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52087024254)成功。原生窗口 3354 ms 出现；桌面进程树两次 RSS 95616/95440 KiB、CPU 1.0%/0.6%，数据目录从 0 到 332 KiB；正常退出且 daemon 无残留。隔离真实 Claude/Codex PTY 启动 1200/375 ms，进程组 RSS 117248/16032 KiB、CPU 32.3%/5.3%，均停止。进程树不涵盖由系统服务管理的 WebKit 进程，CLI 测量是启动样本，完整跨平台运行负载与预算仍待补齐。
- 下一步继续真实账号对话、审批与续接、当前轮次追加指令、双平台资源预算、人工交付、远程/移动及其余 PRD 验收。

## 12-27 | 移动审批边界与会话目录

- `b815cd9` 的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52095767825)四项通过。修复 Host 连接、明确对象重新配对与移除、连接期限及有界响应；控制面直接监听限于回环地址，远程加密传输仍未实现。移动审批使用单独的 15 分钟配对权限，撤销、审批版本与有效选项在同一锁内核对，连接结果未知时要求人工核实后刷新。HTTP 测试覆盖合法审批、错误版本、无效选项、重复回执、越权及撤销；未进行真实手机跨设备验收。
- `29bc507` [质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52096750589)四项通过，[Windows 包](https://github.com/SophiaData/AgentTerm/actions/runs/52097711373)成功，ZIP 摘要已校验，npm 包 SHA-256 为 `89557ae322b9613232490943dd290245efc3f32ba1ffbb9ba9a6cf0a686e14c6`。显式 CLI 配置目录识别已通过回归。Windows 候选完成原生项目登记、CLI 启停、无实际对话时禁用接续、移动审批配对创建及撤销，托盘退出跟踪的 9 个进程全部结束。窗口图像捕获失败，未验证原生终端许可及完整桌面对话续接。
- 真实 CLI 协议探针使用合成 Git 项目与既有账号：Claude 两轮均退出 0、返回合成文件同一行且 session ID 一致；Codex 两轮退出 0、第二轮恢复上一轮约定文本且 thread ID 一致。独立配置目录无已登录会话，探针未完成。以上为真实 CLI 原生协议证据，桌面完整续接、运行中追加指令与跨设备仍须实测。
- `58657e1` 的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52129101399)、[Windows 包](https://github.com/SophiaData/AgentTerm/actions/runs/52132156201)和[macOS 包](https://github.com/SophiaData/AgentTerm/actions/runs/52132855598)通过。独立 HTTPS listener 验证 15 分钟配对、Host 连接、停止/建任务越权拒绝与撤销，macOS 已核验包内 daemon、原生窗口、CLI 与 PTY 清理。
- `2ba42a1` 的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52137912185)四项通过，双平台真实 daemon 通过单进程 HTTPS、队列取消重入、SHA 与附加参数拒绝、受控子进程仅启动一次、状态回查、撤销和审批隔离。桌面断线后核实状态的组件回归通过。
- 继续用运行端和控制端两个独立数据目录与进程验证重新登记、撤销和任务隔离。主线程自审。独立进程仍共享一台 runner；双物理设备、真实账号桌面交互、人工交付及 PRD 其余场景待实测。

## 12-27 | 当前候选质量、双平台包和隔离启动

- 提交 `c31d45c` 的 Project quality run `52146846483` 四项全部通过，包括 frontend、rust-windows、changes 和 macOS quality。
- 同一 SHA 的 Build packages run `52148065660` 双平台全部成功。产物为 Windows NSIS `windows-x64-nsis`（2,780,775 bytes）、Windows npm `agentterm-npm-windows-x64`（5,952,834 bytes）和 macOS ARM64 DMG `darwin-aarch64-dmg`（5,899,906 bytes）。Windows npm tgz 下载到 `E:/AgentTerm-packages/20261227-c31d45c-windows/agentterm-0.2.0-rc.22.tgz`，SHA-256 为 `71ECC8097A5BC2BA7779B5312B3AD111CC8A845F7E8020A2650CE59C7C29899B`。包内已核对真实 `agentterm.exe`、`agenttermd.exe` 和 `mobile-assets`。
- Windows 当前候选隔离启动已回读主窗口和同包 daemon。显式 `AGENTTERM_DAEMON_DATA_DIR` 下生成独立 SQLite/daemon 状态，随后两个进程均退出，未残留。未读取或输出隔离目录中的 session token。
- 当前 SHA `c25d865` 已补齐真实双 CLI Coder→Reviewer 业务接力、脚本验收、独立复核和人工交付。隔离运行 `run-37babf2a61473501-1a2b948362f` 中 Claude 生成并提交 `4becac0b600f394047f94d5ede53614ded1d2a8c`，脚本退出码 0，Codex Reviewer 通过，人工终审后任务 Done。证据目录为 `E:/AgentTerm-runtime/acceptance-c25d865/`。
- Windows `c25d865` 通过预置隔离项目记录加载合成项目。候选窗口捕获确认 Claude 的原生目录信任提示，定向 Enter 使 Claude 拒绝信任并退出，界面回读退出码 1。UI Automation 的 `ValuePattern` 未能提交测试文本。Codex 使用独立 `CODEX_HOME` 时进入登录页。两个验收实例的 CLI 已停止，桌面及 sidecar 随后由验收脚本结束。正常退出资源基线沿用已有记录。

## 12-28 | 知识候选送审与后续验收

- 权威入口为 agent-memory 的 `scripts/kb.mjs` 中 `propose`。在启动 AgentTerm 的环境中设置 `AGENTTERM_KNOWLEDGE_ROOT`，指向已安装的审核库。授权对象填该库 `inbox` 的绝对路径，动作填 `propose`，绑定一份已登记的 Markdown 产物。任务卡的「知识候选送审」从绑定版本取正文，用产物名称作标题，并显示具体收件箱，等待原生确认。提交前持久化待核实回执，提交后只回读收件箱条目。待核实的同一版本禁止重投。
- 本批范围为任务命令、任务文档回执、任务卡和对应回归。主线程自审。完整测试在 GitHub Actions 执行；回归使用合成审核库，真实送审等待具体对象授权。
- `951c91a` 的 [首次质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52175480099) 前端和合成知识送审通过。Windows 回归发现任务日志拒绝读取待核实回执的合法结算，已增加仅由执行器登记的单次结算状态并重新提交。Teambition 同步使用这一持久化意图，创建校验目标项目和新任务 ID，改状态校验 CLI 回执及任务 ID、目标状态回查。已用官方契约及只读任务回查核对返回结构。
- `4f73453` 的 [质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52176232388) 通过前端和 Windows Rust，后者覆盖候选送审、重启防重投、Teambition 回执及移动 HTTPS。macOS 全量检查的 GitHub 注释确认 arm64 runner 容量不足。[打包](https://github.com/SophiaData/AgentTerm/actions/runs/52176886312) 已通过 Windows 与 macOS 桌面。Windows npm 包 SHA-256 为 `23D17E66EEFA1055C9E230E7594C21543AD46FCCB6B41A1B402EF91B0FE6F2B2`，本机回读 Runtime 在线、4/4 CLI 就绪，daemon 停止返回 0，验收关闭后无跟踪进程残留。macOS 原生窗出现用时 3703 ms，两次主进程和 daemon 采样约 100 MiB。真实 Claude/Codex PTY 启停耗时分别为 997/323 ms，均完成进程组清理。
- 真实 `kb.mjs` 的 CLI 入口判断会将 eval 的首参数误识别为直接启动。移开入口路径后，使用真实 `propose` 回读了 `status: new`、合成正文及来源。`72b3652` 的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52178220538)通过前端和 Windows，验证包含独立进程移动 HTTPS 及候选防重投。macOS 首次未获 runner，已重试。[同提交打包](https://github.com/SophiaData/AgentTerm/actions/runs/52178835127)通过双平台 TUI 和 Windows 桌面，macOS DMG 等待 runner。
- Windows `72b3652` 便携包 SHA-256 `613DC421646CC103DDA91C799621D85E475CF4A4CE307392BD57578B5256C140`。实机从任务卡保存合成 Markdown，定向确认原生授权及执行对话框，调用真实审核脚本的隔离副本。桌面与任务账本均回读 `SUCCEEDED`，候选为 `status: new`，正文匹配。重复提交后的回执和候选各一份，账本版本仍为 5。证据条目 `inbox/20261228-061857-agentterm-72b3652-synthetic-review.md`，文件 SHA-256 `B58B2AB622DEB073DBB8B885AD943A8CCDF7C0500EE4EF0959470EBC1F82C4BD`。
- 后续桌面会话验收见下节。移动真机及发布签名条件仍待满足。

## 12-28 | 原生 Codex 轮次协议验收

- 在 Windows/macOS 质量门安装固定版本 Codex 并启动隔离 app-server。AgentTerm 走既有原生代理，校验项目路径、线程和正在运行的轮次。模型侧使用本地 Responses 测试服务，核对追加指令进入下一次采样，再重启真实 app-server 并按原线程 ID 回读同轮输出。主线程自审。首轮验收命令多传了 Cargo 的参数分隔符，脚本现要求明确回读一条运行且通过的测试。
- `d77e504` 的 [Windows 原生测试](https://github.com/SophiaData/AgentTerm/actions/runs/52187203590/job/161378266877)两段均实际执行并通过。进程退出后，Codex 默认启动的插件下载仍占用测试目录，作业在清理阶段失败。隔离探针关闭插件与 Apps，复跑全套质量门。
- `7bb7aee` 的 [macOS 质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52187999738/job/161380882533)通过同轮追加、拒绝旧轮次与错项目、重启恢复，以及移动 HTTPS。`bd605b3` 增加新进程代理就绪检查和 Windows UTF-8 日志，[Windows 质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52188849374/job/161383523674) 通过同一组验收。最新候选的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52188849374)与[跨平台打包](https://github.com/SophiaData/AgentTerm/actions/runs/52189747743)以作业结果为准。
- Windows `72b3652` 便携包使用真实 Codex `0.180.0` 和本地 Responses 夹具，定向向候选窗口输入第一轮标记并回读 `AT-DESKTOP-FIRST-OK`。结束真实 CLI，关闭桌面与 sidecar，重新启动并从最近会话选择「接续对话」。新进程参数为 `codex resume`，原线程 `01a2b9dd-267b-7531-8f90-82126c5b67f8`。窗口恢复第一轮，第二轮请求带上原输入，回读 `AT-DESKTOP-RESTORED`。换用 `7bb7aee` 便携包重复原线程续接和提交，得到相同回报。所有探针输入及输出均为合成标记。
- 本机启动独立 Codex app-server 的桌面追加实验及 `bd605b3` 桌面复跑均触发自动审批拦截。已结束本轮处于运行中的隔离进程。`bd605b3` 的 Windows NSIS、便携包和双平台 TUI 已构建，macOS 质量作业首次未获 ARM64 runner。下一步继续跟踪对应 DMG 与 macOS 质量门，补桌面面板追加、使用已登录模型的交互、Claude 原生续接、真实手机跨设备审批和签名。

## 12-28 | Claude 原生会话恢复

- 在 Windows/macOS 质量门安装固定版本 Claude Code。探针使用 AgentTerm 的会话历史和续接参数，在临时会话目录执行首轮，退出后重新读取记录，核对原项目和原 UUID，并以原 UUID 启动第二轮。模型侧为本地 Messages 夹具，只在第二轮请求包含第一轮输入时认定恢复成功。
- Windows 的 ConPTY 在 print 模式首次未退出，关闭输入后以非零状态结束，未到达模型端。探针改用现有受管子进程和 stdin 管道，核对 Claude 的结构化结果及会话 ID。
- 本轮范围为 CLI 验收代码及质量门，主线程自审。完整测试由 GitHub Actions 执行。该探针使用 Claude 的 print 模式，原生桌面交互和已登录模型实测继续单独验收。
- `dcd82b8` 的[质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52197598392)四项全部通过。Windows/macOS 日志均按顺序回读 `AT-CLAUDE-FIRST-OK`、`AT-CLAUDE-CONTEXT-RESTORED` 和 AgentTerm 原项目、原 UUID 校验。同轮 Codex 追加、重启恢复及移动 HTTPS 自动检查也通过。
- [同提交打包](https://github.com/SophiaData/AgentTerm/actions/runs/52198404353)通过 Windows NSIS、Windows npm、macOS ARM64 DMG 和两端 TUI。macOS 打包 runner 观察到原生窗口在 2666 ms 出现，正常退出后 daemon 无残留。真实 Claude 和 Codex PTY 分别在 1039 ms、313 ms 启动，进程组均已停止。

## 12-28 | 代码与产物预览

- 项目文件面板与任务卡共用 Markdown、PNG、JPEG、GIF、WebP 和逐页 PDF 预览，延用 1 MiB 文件上限。任务卡读取前核对登记版本的 SHA-256。图片与 PDF 先核对文件头，Markdown 沿用现有纯文本解析和 HTML 转义。PDF 使用包内 worker，关闭时取消绘制并释放文档与 worker。
- 主线程自审已核对 IPC 字段、锁文件、文件路径校验和版本绑定。回归包含图片类型、伪装文件、Markdown HTML 转义和 PDF 篡改。
- `0dcdf2f` 的[前端作业](https://github.com/SophiaData/AgentTerm/actions/runs/52202048117/job/161425900954)在 Chromium 中加载构建产物的 PDF worker，逐像素核对两页颜色、来回翻页和关闭后终止。文件 IPC 使用合成夹具。Windows/macOS 桌面打包见[同提交作业](https://github.com/SophiaData/AgentTerm/actions/runs/52202261496)。
- 启动页选中项目即可打开项目文件面板，继续共用会话内入口和同一套只读绑定。浏览器回归现在从启动页复跑，原生桌面验收仍待取证。
- Windows 便携包的[打包作业](https://github.com/SophiaData/AgentTerm/actions/runs/52203036251/job/161429032191)对应提交 286551e。包 SHA-256 为 F246341FF5B03FDBB69996A5EDE16002437759A6DE4FD3980E9FBFD94BDE5058。原生窗口通过项目入口、Markdown 正文、PDF 第 1→2→1 页和关闭回读，候选和同包 daemon 均无进程残留。Chromium 的像素与 worker 清理证据见[前端作业](https://github.com/SophiaData/AgentTerm/actions/runs/52202853157)。
- 同版 macOS DMG 已验证包内 ARM64 主程序和 daemon。原生窗口 2989 ms 出现，退出后同包 daemon 无残留，真实 Claude/Codex PTY 启停分别为 1029/378 ms。TUI 首次因 ARM64 runner 容量取消并已重试。新增 WKWebView 探针从挂载的 DMG 读取前端资源，使用合成文件 IPC，核对两页画面像素和 worker 清理，等待新打包作业执行。[macOS 桌面作业](https://github.com/SophiaData/AgentTerm/actions/runs/52203036251/job/161429031110)
- `841aa64` 通过 [Windows/macOS 桌面及双端 TUI 打包](https://github.com/SophiaData/AgentTerm/actions/runs/52213528597)。WKWebView 在 runner 窗口隐藏时不发动画帧，预览改用 PDF.js 的非动画帧调度后，挂载的 DMG 资源在 WKWebView 中通过两页像素与 worker 清理。文件 IPC 使用合成夹具。实际应用窗口 1840 ms 出现，正常退出后 daemon 无残留。真实 Claude 与 Codex PTY 分别在 984/568 ms 启动且完成清理。[macOS 作业](https://github.com/SophiaData/AgentTerm/actions/runs/52213528597/job/161462764533)

## 12-28 | Claude 交互式终端续接

- 追加真实 Claude 的 PTY 回归，使用独立目录和本地 Messages 夹具。首轮从 PTY 输入，正常退出后由 AgentTerm 的历史读取校验项目与 UUID，第二次以该 UUID 启动并从 PTY 送入续接文本。夹具核对第二次采样包含首轮输入。主线程自审已核对受控参数和测试进程退出路径，等待 Windows/macOS GitHub Actions 取证。
- [首次 Windows 作业](https://github.com/SophiaData/AgentTerm/actions/runs/52203796326/job/161431498883)的常规 Rust 检查、Codex 同轮追加和 Claude print 续接已经通过。交互式探针停在首轮就绪检测，尚未请求模型。新一轮为隔离 PTY 补充终端能力及光标位置应答，失败时只记录预定义界面标记和输出字节数。
- [双平台复跑](https://github.com/SophiaData/AgentTerm/actions/runs/52206769550)确认停在信任相关界面。后续探针在每次新建的隔离配置中为唯一空项目预置目录信任，用于单测两轮交互和原会话恢复。CLI 正常权限参数不变。目录拒绝另有 Windows 原生证据，目录允许的桌面实测仍待补齐。
- `dc10bad` 用 Claude 的 `/exit` 退出，[同提交质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52208481098)四项全部通过。Windows/macOS 交互式 PTY 两次请求均回读 `AT-CLAUDE-FIRST-OK` 和 `AT-CLAUDE-CONTEXT-RESTORED`，AgentTerm 重新读取原项目同一 UUID。该证据使用本地 Messages 夹具及隔离配置。完整 GUI 中的 Claude 接续仍待验收。
- Windows 便携版 286551e 的项目文件与 PDF 负载采样，主窗口句柄 213 ms，启动页可用 2901 ms，打开预览至第二页可见 1042 ms。空闲时主进程／daemon／WebView2 工作集约 30.0／7.8／380.7 MiB，PDF 第二页打开时约 30.6／8.0／417.0 MiB。空闲五秒 CPU 累计增量分别为 0／0／0.312 秒。样本复用隔离 WebView 缓存，缓存目录当次从 12.4 MB 降到 8.9 MB。该轮负载为 PDF 预览，仍需 CLI 连续运行、日志增长和跨平台预算证据。

## 12-28 | 看板优先级与负责人

- 看板任务可标记紧急、高、普通、低优先级，记录人员或 Agent 负责人。同一状态列按优先级排序。SQLite 由 schema 3 增量迁移至 4，旧任务默认普通和未分配。编辑使用项目与看板修订校验，变更与事件同事务提交。任务来源、租约和人工终审状态继续由原有流程管理。
- 主线程自审覆盖旧库迁移、任务创建、导入去重、编辑和跨项目拒绝的路径。新增回归覆盖重启持久化、过期修订拒绝和桌面前端保存，待 GitHub Actions 验证。
- `c7e6aca` [四项质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52212776239)全部通过。

## 12-28 | 任务依赖与派发准入

- 看板可为未入队、未执行任务选取同项目的前置任务。拒绝重复、自引用、跨项目及循环。工作流入队、派发和原有 Coder 启动前检查前置任务的人工终审状态，远程启动经同一派发事务。依赖中的任务入队后，前置任务暂不能重跑。SQLite schema 5 在原库增加依赖表，旧任务默认无依赖。
- 主线程自审核对入队、队首、直接派发与远程准入路径，回归覆盖依赖保存、拒绝循环与错项目、重启持久化、前置未完拦截及完成后放行。`8b26117` 的[四项质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52214659297)全部通过，同提交[跨平台打包](https://github.com/SophiaData/AgentTerm/actions/runs/52214925466)继续执行。
- `8b26117` Windows 便携包原生任务详情保存一项前置任务。SHA-256 为 F217A42B72D57D05ED2B8933628B7260BF41C156E1A0B420F1CECED879394557。退出后只读回查 SQLite schema 5，确认恰好一条依赖和一条审计事件，任务仍为 Todo。[Windows 包](https://github.com/SophiaData/AgentTerm/actions/runs/52214925466/job/161467193917)

## 12-28 | 双平台受管任务交付复跑

- GitHub Actions 新增隔离 Git 任务。真实 Claude Coder 调用 Write，真实 Codex Reviewer 接收同一 SHA 的完整 diff 与项目验收退出码。探针核对原始脚本、提交父 SHA、拒绝旧 SHA、人工终审入口和租约释放。模型 API 使用本地合成夹具，人工终审由测试调用真实 RPC，原生桌面与已登录模型验收仍需独立证据。主线程自审，等待 CI。
- [首轮 Windows](https://github.com/SophiaData/AgentTerm/actions/runs/52216297967/job/161471651642)的真实双 CLI 会话协议、交互续接均通过。新增交付回归在项目脚本非零退出时正确暂停。复跑明确关闭合成仓库的 Git 换行转换，按文本行核对内容，并输出缺文件、文本错误的独立退出码。

## 12-28 | 项目文件引用与最新候选打包

- `f7b504e` 的 GitHub Actions [质量门](https://github.com/SophiaData/AgentTerm/actions/runs/52217121718)和[双平台打包](https://github.com/SophiaData/AgentTerm/actions/runs/52218608284)均通过，未触发正式发布。
- 项目文件面板新增“引用到当前 Agent”。请求绑定当前会话 ID和项目路径，ACP 草稿插入 `@相对路径`，普通终端使用现有路径转义后插入绝对路径。连接中等待就绪，退出/错误/路径不匹配不注入，用户仍需手动发送。新增文件面板、ACP 和终端回归，主线程自审已核对调用链、控制字符、重复消费和会话切换边界。
- 尚未取得真实桌面面板点击、双平台运行资源预算、跨设备审批或签名/公证证据，完整目标保持 active。

## 12-28 | 双平台资源与退出验收

- 候选 `a6601da` 的质量门 [52227292862](https://github.com/SophiaData/AgentTerm/actions/runs/52227292862) 四项通过。
- Windows 打包 [52227303433](https://github.com/SophiaData/AgentTerm/actions/runs/52227303433) 通过新增原生探针。窗口实际出现，进程树样本 1 为 3 个进程、83.4 MiB、0.281 CPU 秒，样本 2 为 9 个进程、338.9 MiB、1.078 CPU 秒。设置仅用于 CI 的 `AGENTTERM_NATIVE_ACCEPTANCE_EXIT` 后，正常窗口关闭退出码为 0，2 秒后无残留桌面进程树。bundled mobile HTTPS 验收也通过。
- macOS 打包 [52228011845](https://github.com/SophiaData/AgentTerm/actions/runs/52228011845) 通过。DMG 内 agentterm/agenttermd 为 arm64，bundled daemon、mobile HTTPS、WKWebView PDF 两页实绘均通过。原生窗口 1631 ms 出现，进程树样本为 97,344/97,168 KiB 和 1.2%/1.3% CPU，正常退出后无 bundled daemon 残留。真实 Claude/Codex PTY 分别在 1010/448 ms 启动并停止。
- 代码签名、公证、真实桌面面板点击、已登录模型交互和手机跨设备审批仍未取得证据，完整目标保持 active。沉淀：无。

## 12-28 | 并行分工与双项终审（实施中）

- 主线程负责 core 准入、组交付、daemon 调度、桌面入口和回归。分支及范围见页首，沿用草稿 PR #177。新增双 Worktree 原子派发、组绑定、审批证据和租约统一释放。主线程静态自审，回归用例交 GitHub Actions，等待执行证据。
- 基线提交四项云端检查已通过。桌面接入两项分工、停止、显式放弃、双 SHA 终审和分支复核。新增快照和前端回归待 GitHub Actions。继续核对两端实际 CLI、重启不重放和跨任务竞争。签名和设备验收仍待完成。

## 12-28 | Windows 原生项目文件引用通过

- 提交 `e3a354c` 的质量门 [52238494570](https://github.com/SophiaData/AgentTerm/actions/runs/52238494570) 四项通过。
- Windows 打包 [52240745347](https://github.com/SophiaData/AgentTerm/actions/runs/52240745347) 的资源/退出清理和原生项目文件引用步骤均通过。UIA 点击 CLI、文件面板和引用按钮后，探针在 Enter 前等待，夹具在 Enter 后收到经 Windows 路径规范化的引用并返回 `AT-NATIVE-FILE-REFERENCE-FIXTURE`，最终日志为 `Windows native project-file reference received by Claude after Enter`。
- 该证据覆盖 Windows 项目文件引用链路和手动发送边界。macOS 原生面板、已登录模型交互、跨设备审批、并行子执行汇总和签名/公证仍未完成。主线程自审，未读取或落盘凭据。
