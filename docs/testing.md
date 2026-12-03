# Testing policy

## 2026-12-03 运行恢复判定与接回

- 两路 `claude -p` 分别实现只读进程判定与恢复界面，主代理统一接入原领取、项目登记和账本事务。账本测试发现的返回类型错误已退回开发子会话按真实接口修正。
- 前端组件、入口集成与既有方案测试合计 16 项通过。账本恢复 3 项通过，验证旧宿主退出、保持代次与方案、递增版本并拒绝旧票据；仍存活的旧宿主不允许接管。只读判定 4 项覆盖空集合、缺启动身份、PID 复用和未知状态。
- 完整汇总尚未写盘或存在缺失退出回执时仍保留占用。本切片仅开放证据齐全后的接回，原生中断压力场景继续按完整首版验收矩阵处理。
- 额外回归核对启动过但未写入汇总的 B 工作项，其缺失退出回执会阻断恢复。临时忽略 `terminal_exit` 时该测试失败，恢复原源码后通过。
- 独立审核累计三次，后端全范围片段第一次超时，界面审核第二次 `PASS`，后端判定与账本迁移第三次 `PASS`。两条审核都记录了具体覆盖范围。
- 完整检查曾因一处 Clippy 嵌套条件规范失败，已由开发子会话按反馈修正。最终产品提交 `e24064ef855daa2f2219ca53b69b3083fe8f7301` 的 [三平台检查](https://github.com/SophiaData/AgentTerm/actions/runs/47086800377) 和 [Windows 打包及桌面试用](https://github.com/SophiaData/AgentTerm/actions/runs/47088225154) 全部通过。
- 最新便携程序位于 `E:/AgentTerm/demo-e24064e-20261203/app/agentterm.exe`，EXE 摘要与构建清单和试用进程一致。附带的并行 Demo 产物来自原产品 `f1121ac`，两种版本身份在目录内的 `manifest.json` 明确记录，导出候选再次验收通过。

## 2026-12-03 Windows Demo 并行、集成与脚本验收

- Claude 命令编写了判定、回执、验收和就绪选择模块，主代理审核、修正接口及证据漏查后整合。后续两个 `claude -p` 并发分别完成验收调用记录和候选清单校验，主代理统一审核并串行测试。
- 本机完整合成测试验证 A/B 两个真实 Claude 进程有执行重叠，C 在两项结束并集成后读取上游。测试在 B 回执中注入总额 24，冻结脚本退出 0 时仍判失败。重做 B 和 C 后总额为 25，A 复用原派发身份，UI/TOTAL/DOC 三项断言全部通过。
- 初始的提示词故障注入不稳定，已改为测试中的确定性注入。产物命名偏差使用受约束的输出 schema 和宿主完整清单比较防止复发。
- 运行中断恢复、macOS 原生交互和用户实际接收整项交付尚未由该合成测试覆盖。最终打包及验证证据按固定提交单独记录。
- 最终本机定向前端 28 项、受管任务 49 项通过，3 项真实 CLI 专项默认忽略，其中完整并行 Demo 已显式执行通过。最新候选为 `5cfc09e3fc7577b65584cf4103901d657bed45b0`，失败轮两个 worker PID 为 15772、44352，重做后的 A 沿用 15772 的原回执。产物与回执保存在 `backups/demo-pipeline-20261203/evidence-final/`。
- 审核累计三次。首次交付判定片段审查为 `BLOCKED`，已补齐实际调用记录、非 Git 完整清单及确认后锁内复核。第二次后端增量审查为 `PASS`。第三次独立前端审查超时，前端暂无 Claude 结论，主代理已完成差异核对与定向交互测试。
- 固定产品提交 `f1121ac0a2f7dd3ae8dc92905dbd0bfd352dab21` 的 [三平台完整检查](https://github.com/SophiaData/AgentTerm/actions/runs/47076074660) 全部通过；同一提交的 [Windows 打包与桌面试用](https://github.com/SophiaData/AgentTerm/actions/runs/47077901834) 通过。便携 EXE 已与构建清单和原生试用进程摘要比对，八张截图摘要一致。桌面试用覆盖登记、批准、领取、重启接回、取消和历史查看；真实完整运行证据来自本机合成专项。
- Demo 目录为 `E:/AgentTerm/demo-f1121ac-20261203/`，包含便携程序、生成的页面和代码、两轮结果、冻结验收脚本与运行文档。导出产物再次执行验收脚本，三项断言通过，回执为 `local-recheck.json`。

## 2026-12-03 M2 独立代码工作树

- 本机真实 Claude 专项在独立工作树生成 `TOTAL = 25` 和文本产物，宿主核对独立提交的父提交、路径和摘要，原项目文件为 `TOTAL = 0`。工作树回归覆盖禁止越界和大小写变体，并使用长目录和 Windows 规范路径。旧交付的丢回执恢复回归通过。
- 首次 Claude 审核因会话中断未取得结果，第二次审核批准和提交关键路径返回 `PASS`。对其提出的 Windows 大小写边界增加写入前拒绝与回归。

## 2026-12-03 M2 首个文本产物工作项

- Windows 定向前端 28 项与受管任务常规 Rust 30 项通过。另在本机显式运行需要 Claude 登录态的专项，真实 Claude 进程在隔离目录退出 0，宿主保存并核对了结果 `25`、进程和产物摘要。专项未用生产数据，脚本验收仍为 `notRun`。
- Claude 首次只读审核产物范围、运行回执和释放条件返回 `PASS`。主代理核对进程启动回调先于输入、路径拒绝反斜杠和大小写重名、终态后读回新账本版本。产品界面交互另由定向测试覆盖。
- 固定提交 `2c0dc60` 的 [三平台检查](https://github.com/SophiaData/AgentTerm/actions/runs/47043923610) 全部通过。

## 2026-12-03 M1 领取与接回

- Windows 定向前端 81 项，受管任务 28 项，既有账本 31 项通过、1 项忽略，以及收件箱占用回归 1 项通过。跨项目竞争只领取一项，同请求重试保持原派发身份，接回后的旧票据不能释放执行位置。去掉账本版本比较的变异被回归检出，恢复后 28 项通过。
- Claude 首次审核整块产品差异超时，第二次审核领取和接回的五个关键函数，返回 `PASS`。主代理自检覆盖旧操作入口和界面。Windows 桌面试用核对首次领取、冷重启接回与取消领取。
- 产品提交 `f6109d9` 的 [三平台检查](https://github.com/SophiaData/AgentTerm/actions/runs/47042182063) 和 [Windows 原生试用](https://github.com/SophiaData/AgentTerm/actions/runs/47042231012) 均通过。回执记录同一代次依次为 `reserved`、`recoveredReserved`、`idle`，接回保留原方案和派发身份材料，账本每次推进一个版本。

## 2026-12-03 M1 领取前核对

- Windows 前端定向 25 项、受管任务 Rust 定向 25 项及账本只读回归 1 项通过。覆盖未批准、历史和失效批准，以及其他项目占用、未初始化账本和未完成归档。检查通过时回执绑定方案、项目登记、冻结契约和观测到的账本版本。
- 临时反转占用判断时，跨项目占用回归按预期失败。按摘要恢复源码后复跑通过。模板契约 15 项通过。
- `claude` 第 1 次只读审核四份产品代码文件，返回 `PASS`，无阻塞项。主代理复核旧版和失效批准的状态、Tauri 注册、账本只读接口及归档标记路径。审核结论覆盖产品差异，运行结果按实际构建另行核对。
- 产品提交 `5290bf84d4ff888b2dd8c4d37511d7428223b81e` 的 [三平台质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/47031553059) 和 [Windows 打包与原生试用](https://github.com/SophiaData/AgentTerm/actions/runs/47032304860) 均通过。打包版的回执记录了原生批准后显示的空闲提示和无前置依赖的 `work` 工作项，并确认核对前后的账本文件一致。真实领取和执行属于后续切片。

## 2026-12-03 M1 任务方案详情

- 单 worker 定向前端回归通过 78 项，覆盖表单提交、工作区入口、当前版绑定、历史只读、取消确认、脚本变更失效与跨项目迟到回执。定向 Windows Rust 回归通过 22 项，新增宿主方案发现和受限文件摘要检查。
- 临时允许历史版本显示编辑入口，历史只读回归按预期失败。变异命令误将范围扩大到单 worker 的全量前端测试，源码按摘要恢复后定向 78 项重新通过。
- Windows 原生脚本接入打包产物试用流程，在隔离的合成项目中点按保存、系统对话框取消和批准，检测脚本变更，修订后冷重启并回看历史。脚本核对宿主记录、运行窗口和打包 EXE 的身份。证据以实际 GitHub 作业回执为准，合成审批用于功能验证。
- 产品提交 `4d14ba5ca0f73f211b622d83d03bf22efb8bdcc6` 的 [三平台质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/47017994836) 和 [Windows 打包与原生试用](https://github.com/SophiaData/AgentTerm/actions/runs/47018873335) 全部通过。已回读两个启动进程、原生取消和批准、脚本变更后旧批准失效、重新保存后的契约及历史记录。历史页显示本机原批准和文件差异说明，只有当前版本可编辑与确认。验证了两张截图与对应运行进程，验收状态始终为尚未执行。
- Claude 命令试跑使用本机已装的 Claude Code 2.1.335。首次审核界面切片全部代码差异超时。第二次审核 `5e19abe` 至 `4d14ba5` 的历史文件提示及两处回归，返回 `PASS`。主代理复查了历史状态枚举、原生脚本要求匹配全部期望文本和试用夹具变更。结论覆盖此次送审的三个文件。

## 2026-12-03 M1 方案修订与批准回执

- Windows 单线程执行 `cargo test --manifest-path src-tauri/Cargo.toml managed_tasks --lib -- --test-threads=1`，20 项通过。新增 6 项覆盖历史批准保留、恢复同内容后仍拒绝旧版本批准、脚本契约修订、中断修订重试、摘要自洽的错误批准、同路径重新登记失效。
- 临时跳过批准时的版本号比较，旧确认回归检出错误批准导致日志重放失败。按摘要恢复源码后，20 项重新通过。Rust 格式、修改文档的 Prettier、治理文件与 `git diff --check` 检查通过。
- 证据覆盖宿主存储与身份校验，系统确认框的实际点按和任务详情操作待验。方案批准状态保持 `acceptanceStatus=notRun`。主代理串行自检。
- 产品提交 `89ad4693114c41c826daa0ead643c3b01c3c41ce` 的 [GitHub 质量检查 47009087288](https://github.com/SophiaData/AgentTerm/actions/runs/47009087288) 在 Windows、macOS、Ubuntu 均通过。逐项日志确认 Windows 20 项受管任务测试，macOS 和 Ubuntu 各 21 项。跨项目回归也核对了同名项目在确认窗口中显示各自的目录。

## 2026-12-03 M1 任务规格存储切片

新增宿主保存/读取入口、通用工作项与依赖校验、任务/子项 Markdown、冻结脚本引用和初始 `specSaved` 日志。完整范围与未验边界见 [实现记录](specs/agentterm-m1-storage.md)。旧 delivery 放行规则没有放宽，本切片不返回验收通过。

- `cargo test --manifest-path src-tauri/Cargo.toml managed_tasks --lib -- --test-threads=1`：Windows 14 passed，0 failed；Unix 链接用例留给 CI。
- 跳过脚本摘要比较的变异被目标用例检出，恢复源码摘要后 14 项重跑通过；原型 5 项不计最终证据。
- `python scripts/configure_project.py --name AgentTerm --stack mixed`：只读配置核对通过；`python scripts/verify_project.py` 与 15 项模板契约通过。Rust 格式已检查，完整质量门交 GitHub。
- 本轮只有主代理单线程实施，未调用 cc 或独立模型验收。尚未进行 UI/实装/真实 Agent/真实验收脚本运行，不能从保存成功推导任务验收通过。

GitHub 完整检查：[46923035551](https://github.com/SophiaData/AgentTerm/actions/runs/46923035551)，固定产品提交 `cc78cfe6b81480e5f485dc43a4496c6559d36cc6`，Windows、macOS、Ubuntu 全部 success。日志逐项读回新增测试：Windows 14 项、macOS/Linux 各 15 项（含链接拒绝）均通过。Rust 主库 Windows 360 passed/17 ignored、macOS/Linux 362 passed/4 ignored；已有忽略的原生/真实 CLI 专项未计通过。草稿 [PR #122](https://github.com/SophiaData/AgentTerm/pull/122) 基于 PR #117 分支。

此后的收尾提交只更新文档证据，产品文件与 `cc78cfe` 相同，不重跑完整构建、不宣称文档提交另外取得产品测试。没有打包、覆盖安装或合并。

## 2026-12-02 轻量多 Agent 首版规格（文档任务）

本轮以 AgentTerm `a36e36f`、Multica `35b54a3`、Orca `33e2c0c` 为基线，完成核心机制研究和首版规格草案。用户已确认一个主任务内可并行；现有代码主要为结构化改动的串行交付，新增并行、依赖、集成与版本验收仍待实现。

检查范围为新增文档、直接入口变更、引用、需求/验收映射和主代理自审，结果见 [文档自审](specs/agentterm-v1-review.md)。本轮不运行产品测试、不打包、不替换安装、不沿用历史 CI 冒充新功能通过。没有调用 cc 或独立 reviewer。v0.2 将模型复核从产品验收门槛移除，新增任务文档/日志与受信脚本契约；当前 15 项需求、27 项验收场景都是待实现目标。实际文档检查结果见自审记录，不是产品脚本验收通过。

试用分支首次在推送 `aa38478` 后自动产出 Windows 安装包和桌面 npm 包、macOS DMG 和两端的 TUI。GitHub Windows runner 对本次桌面包执行项目登记、保存和冷重启试用通过。[自动打包与项目试用](https://github.com/SophiaData/AgentTerm/actions/runs/46857719355) · [三平台质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46857731026)

## 2026-12-02 Windows 试用包的项目登记和冷重启

`4f27ced` 的 GitHub Windows runner 从本次打出的桌面包提取 EXE，在原生窗口读回空目录、登记项目、保存说明和执行上下文，再启动第二个进程，搜索同一项目并读回这两个字段。回执记录了两次进程的映像摘要和四张窗口截图。Windows 和 macOS、Linux 的质量检查均通过。[原生试用与制品](https://github.com/SophiaData/AgentTerm/actions/runs/46851927681) · [三平台质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46851942532)

本机 EXE 的 SHA-256 为 `a4b891e3013a7b91ca32183d5f90954c818f51f66617f5d9aad82fdd6d724854`，与 GitHub 原生回执一致。北京时间 17:48，桌面和开始菜单均已读回 `app-4f27ced/agentterm.exe`。当时的活动窗口仍属于 `app-bbf5f58`。

## 2026-12-02 从登记完成到进入接单队列

任务登记详情会在正文说明这张单为什么还没接到。试运行名单外的原单显示子任务 ID，可直接打开原有接单设置并返回。队列分组与详情使用同一份状态判断。第三次登记拿到有效回执的任务按实际接单条件归类。

三份定向前端测试通过 56 项。用例从新建任务进入登记详情，在同一张单上打开设置并返回，模拟刷新后的新名单，再跟随扫描结果进入唯一的任务详情。另行覆盖接单暂停、预览、夜间和等待整点扫描。测试数据和配置均在隔离的组件环境内。

窄窗提交 `10d68a8` 的三平台质量检查通过。Windows 构建生成了 EXE，首次原生试用在搜索项目目录时失败，项目登记及跨重启回读尚待重跑。[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46839160912) · [首次原生试用](https://github.com/SophiaData/AgentTerm/actions/runs/46839268220)

提交 `a11c02d` 的三平台质量检查通过，Windows 日志含 8 项运行轨迹、6 项关联 PR 测试，以及归档替换时读取项目登记的回归。第二次原生试用的搜索成功打开了「全部项目」，驱动读取空目录文案时失败。失败截图显示了空目录，项目保存和重启待验。用应用相同的 GitHub 关联字段查询真实 Issue #88，结果为开放、关联 PR 为 0、无下一页。[三平台检查](https://github.com/SophiaData/AgentTerm/actions/runs/46843037808) · [Windows 原生试用](https://github.com/SophiaData/AgentTerm/actions/runs/46843028178) · [Issue #88](https://github.com/gtk96/dw-modeling-template/issues/88)

## 2026-12-02 窄窗任务详情与项目登记归档

在 Multica 的 740 × 565 内容视口内，GIIK-3 默认用整行展示正文。左侧按钮打开工作导航，右侧按钮打开宽 384 CSS px 的属性层。AgentTerm 的钉钉任务详情按此方式展开导航和属性；返回队列位于更多操作。窄窗属性层可用 Esc 关闭并返回原按钮，宽窗沿用可拖动的属性栏。

任务页和应用入口的 42 项前端定向测试通过。窄窗用例核对打开属性、取消、导航关闭后的焦点、原留言草稿和返回队列。另有三项 Rust 用例覆盖项目登记归档替换期间的重试及持久错误。完整 CI、制品与原生操作按各自提交留证。

共享 Chromium 使用 `10d68a8` 的 GitHub 前端和隔离任务，740 × 900 与 1366 × 900 两档交互通过 33 项检查。740 宽的正文占满 740 像素，文字区 696 像素，属性弹层 384 像素。1366 宽的默认工作栏为 280 像素、属性栏 400 像素，当时参考应用保存的栏宽为 320 和 302 像素。关闭面板后焦点返回入口，未发送的留言保持。11 张截图及逐项记录保存在工作树 `backups/compact-task-page-20261202-153235-6376/trial-10d68a8/verified`。[GitHub 前端制品作业](https://github.com/SophiaData/AgentTerm/actions/runs/46839160912/job/143315030772)

## 2026-12-02 试用前的审批、项目资料与关联 PR 回归

升级前待批、缺少项目资料快照的方案可从任务详情退回重拟。写入审批时也校验快照，旧版已批准的方案继续按原摘要核对。人工退回只为新方案重新计算三次规划机会，所有历史轮次仍可追溯。迟到的工作台首次回执应保留项目说明输入框及其草稿。项目移除绑定登记和资料版本，关联 PR 的长评论在同一游标缩小分页后重读。

5 份定向前端测试单 worker 通过 69 项。测试覆盖项目草稿、同路径重新登记、旧方案退回、PR 网络失败后原位重试与 head 变化。上一个提交 `06768f2` 的[三平台检查](https://github.com/SophiaData/AgentTerm/actions/runs/46824338130)和[Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/46824398480)均通过。上述新修复的完整结果和实装另按其提交留证。

通过本机共享浏览器打开 Multica 的 GIIK-3。记录了 2543 × 1204、1366 × 900 和 740 × 565 三个内容视口的整页截图和实际尺寸。宽、中视口的工作栏均为 320 CSS px、顶栏为 48，窄视口隐藏工作栏。此次引用的右栏宽 302。证据保存在 `E:/AgentTerm-packages/20261202-p07-layout`。

试用提交 `b1de64d4436ae171f01a2d8927df42eeda60643e` 的三平台检查与 Windows 打包均通过。Windows 测试日志逐项确认旧方案拒批与三轮上限、登记锁竞争、长 PR 分页及重开后从磁盘读取真实子进程和测试产物。下载制品 15580795511 的 SHA-256 与 GitHub 一致，为 `1774c92e423c56f2b782e133112c2c66215158e629ecd938868509bb74513aca`，解包的 EXE 为 `53916cbaf4b632f32b10c9115b7d02da11a9a5efa23a0693aadabe17e77ccfb0`。[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46830822457) · [Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/46830947243)

北京时间 15:20，桌面和开始菜单均已读回 `E:/AgentTerm/app-b1de64d/agentterm.exe`。原快捷方式保存在 `E:/AgentTerm/rollback-bbf5f58-before-b1de64d`。当时旧窗口 PID 41900 持有两个 Claude 会话，因此保留运行。制品和快捷方式回执位于 `E:/AgentTerm-packages/20261202-b1de64d`。原生新版窗口、该版本跨重启的视图和业务记录仍待核对。

## 2026-12-02 项目、运行轨迹和关联 PR 对照

- 共享浏览器在本机 Multica 的工作导航打开项目目录、已有项目，再返回原任务列表。2560 × 1215 CSS 像素视口下，应用栏宽 56，当前工作栏宽 320，目录表头和数据行高 36。项目详情保留工作导航，概览与活动页签高 47，属性和动态位于右栏。此轮操作只读。
- AgentTerm 项目搜索及工作导航均能打开项目资料，也能返回该项目筛选。方案冻结项目资料，人工确认再次核对同一登记和版本，后续 Agent 输入按已确认的快照生成。旧方案沿用原有版本算法。运行窗口读取实际记录的进程、退出及产物摘要，费用无回执时显示未知。关联 PR 依照 Issue 去 GitHub 读取，检查按当前 head 筛验，评审保留其自身提交。
- 五份前端定向回归单 worker 联跑 64 项通过，涵盖项目目录和详情布局、搜索到项目、侧栏返回、视图目录焦点、运行窗口掉线后接回原 PID、PR 旧检查与跨单迟到响应。这里的 IPC 由测试提供。同提交的 Rust、受控真实子进程、GitHub 制品和 Windows 操作分别取证。

## 2026-12-02 收件箱和视图的 Windows 日常版

提交 `bbf5f58d7851d85b58b8ab770594b91e620d25a7` 的三平台质量检查和 Windows 构建均成功。GitHub 制品 15572593176 的 SHA-256 与下载结果均为 `498cefcb4616762534f8a22ed87d3b48cb6426369f5c767c0d1ebe412ec73a80`。实际程序 SHA-256 为 `b78a390954347d8773e18ac836ea7ab81a26a9ffdbc6e3078f0e89012f215726`。[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46816304438) · [Windows 构建](https://github.com/SophiaData/AgentTerm/actions/runs/46816318675)

桌面和开始菜单均指向 `E:/AgentTerm/app-bbf5f58/agentterm.exe`。回退快捷方式保存在 `E:/AgentTerm/rollback-338d20a-before-bbf5f58`。在 1116 × 759 像素外窗实际点击了收件箱、稍后、归档、全部视图、返回列表及子单 #88。#88 仍排队，本地任务「定位昨日有效单」占用执行位置并等待核实。原生回执与整窗截图位于 `E:/AgentTerm-packages/20261202-bbf5f58`。目录标题聚焦时出现突出的边框，已记录到下一版。此轮未验证保存视图的跨重启回读。

## 2026-12-02 收件箱、保存视图和会话恢复

- 工作台入口的 22 项回归覆盖原任务返回、不同来源的收件箱、已读操作与人工审批、从主区应用保存视图，以及已移除项目时保持空结果。宽窗按 Esc、窄窗用返回按钮，焦点分别回到侧栏入口和“工作”按钮。
- 单 worker 联跑工作台、收件箱、视图目录、会话启动与恢复及应用入口，共 6 份测试、108 项通过。此轮使用 jsdom 和模拟 IPC。整仓 TypeScript 检查通过。Rust 跨进程用例、原生 UI 和制品对应的提交另记。
- 参考端操作“新建视图”时，本机 Multica 立即创建了一个私有视图并进入改名。保留此次创建的记录。AgentTerm 用本地草稿编辑，保存后核对后端返回的视图身份和版本。

## 2026-12-02 工作区导航与任务详情

- 单 worker 联跑外壳、接单、提交、工作台、搜索、小队、聊天、自动化、分栏共 13 份定向测试，154 项通过。结果覆盖从其他模块搜索并返回原单、审批前状态、子任务独立草稿、过期 ACP 快照、调度读回以及窗口缩窄时取消拖动。
- 共享浏览器在本机 Multica 打开了 GIIK-3。2560 像素视口内应用栏宽 56 像素。AgentTerm 使用真实组件和合成 Tauri 读接口，实际打开任务，读回标题和父任务预填，再切换团队并返回原详情。宽屏正文宽 1056 像素，右栏默认宽 400 像素。720 像素视口在收起工作导航后焦点回到“工作”，页面无横向溢出。
- 本地测试期间没有创建业务子单或审批。Windows 制品、真实子任务登记回执、跑动中的 ACP 会话和各支持平台的 Rust 测试另行核对。真实写入与上线审批按原有权限执行。

## 2026-12-02 · 并行实施约定

- 本轮按用户指定的三路并行推进，分别负责工作区集成、聊天与小队、自动化与分栏。每个文件由一方修改。测试单 worker，完整质量门和打包走 GitHub Actions。

## 2026-12-02 · Multica 对齐第一批界面与登记链（开发中）

- 本轮完成接单工作台、任务登记编辑器和登记发件箱的第一批对齐。工作台把收件箱原因、当前卡点和可执行动作放到任务详情前段，登记编辑器改为标题/描述/属性/底部操作的连续编辑布局，登记请求继续沿用持久 request id、来源绑定、回执核对和三轮上限。对应源码为 `src/TeambitionDelivery.tsx`、`src/styles.css`、`src/TaskSubmission.tsx`、`src/TaskSubmission.css`、`src-tauri/src/delivery/submissions.rs`。
- `pnpm test src/TaskSubmission.test.tsx src/TeambitionDelivery.test.tsx src/App.dom.test.tsx --run`：3 个文件、38 项通过。`pnpm exec tsc --noEmit`、目标文件 Prettier、目标文件 `git diff --check` 通过。前端共享浏览器已核对登记编辑器 1280×800、360×540、320×400 三种尺寸，以及工作台 430、900、1000、1440、1951 像素宽度的布局和横向溢出。
- 本轮没有真实写入 Teambition，没有在 Windows 安装版验收，也没有本地运行 Cargo。此前本地 Cargo 编译因磁盘空间不足中止，失败 target 已移出工作区并送回收站。Rust 定向测试、`pnpm check`、三端质量门和 Windows 打包统一等待 GitHub Actions，不把前端绿灯或历史 CI 当成本轮完整通过。
- 当前状态仍是开发增量，未打包、未替换日常版、未完成人工上线审批。真实 Teambition 写入、Windows 原生重启恢复、同尺寸安装版对照和 GitHub Actions 回执仍待完成。

## 2026-12-02 · GitHub 质量门与 Windows 安装回读

- 质量门运行 [46696409717](https://github.com/SophiaData/AgentTerm/actions/runs/46696409717)，固定提交 `b3a741be227cbf64659c015052cb93318895e92b`。Ubuntu、macOS、Windows 三个 job 均成功，包含前端测试/类型检查/构建、Rust fmt/clippy/测试和 TUI 检查。此前运行 [46694675924](https://github.com/SophiaData/AgentTerm/actions/runs/46694675924) 仅因19份新增 Multica文档未格式化而失败，格式化后重新通过。
- Windows x64打包运行 [46699051509](https://github.com/SophiaData/AgentTerm/actions/runs/46699051509)，固定同一提交并成功生成 `windows-x64-nsis` 与 `agentterm-npm-windows-x64`。NSIS制品SHA-256为 `01F3ABDD9793E0E1B9F58C6E2478ED81C75D88C6D7C04DFAFEC81010F27E3B8C`，npm制品SHA-256为 `385602776B0BAAAC8F4AE12BDAAF24EA9F7800CDFBEF66466A2FE4305B7CE03F`。
- Windows安装器退出码为0。新版本安装到 `E:/AgentTerm/app-b3a741b`，旧版本保留在 `E:/AgentTerm/rollback-a85c488-before-b3a741b`；桌面和开始菜单快捷方式均已指向新版本，运行进程路径为 `E:/AgentTerm/app-b3a741b/agentterm.exe`。原生UI Automation回读记录在 `E:/AgentTerm-packages/20261202-b3a741b-native-controls.json`，进程身份、窗口入口“任务与接单”和无人工审批弹窗均已读到。
- 本轮没有真实写入Teambition、没有创建任务、没有执行扫描或审批。窗口截图因Windows前台焦点竞争被探针拒绝，未把截图写成通过证据。真实创建登记、Windows重启恢复、同尺寸安装版视觉对照、人工审批和正式发布仍未验。

## 2026-12-02 · 团队工作区第二批实现

- 新增 `TeamWorkspace`，把 AgentTerm 已有的工具检测、项目列表和本机 CLI 会话按 Multica 团队页的信息层级展示。侧栏包含智能体、小队与成员、资源，主区显示工具状态、运行时、版本、最近活跃会话和运行次数。多人邀请、云端小队和伪造在线状态没有加入。
- `pnpm test src/TeamWorkspace.test.tsx src/App.dom.test.tsx --run`：2个文件、16项通过。`pnpm exec tsc --noEmit`、目标文件 ESLint、Prettier和diff检查通过。真实 Windows 安装版的团队入口截图和跨重启回读待 GitHub 构建后执行。

## 2026-12-02 · 团队工作区 Windows 回读

- 第二批质量门运行 [46719063194](https://github.com/SophiaData/AgentTerm/actions/runs/46719063194)，Ubuntu、macOS、Windows 全部成功。Windows 制品运行 [46720530561](https://github.com/SophiaData/AgentTerm/actions/runs/46720530561) 成功生成，NSIS SHA-256 为 `7FD127F2E1562C85C19FCE76F6524362C87CD8483D37DC44575D5692ACD340AF`，npm 包 SHA-256 为 `44058F091752031526620761FC978C3887575BEE2FD4BD76BDB82137E21DFE15`。
- 制品已安装到 `E:/AgentTerm/app-645fa9f`，旧版保留在 `E:/AgentTerm/rollback-b3a741b-before-645fa9f`。进程和快捷方式均指向新版本，UI Automation 读取到团队入口以及“团队”“智能体”“小队与成员”“资源”“Claude Code”“Codex”元素，证据脚本只读且没有触发任务或外部写入。
- 本轮没有真实写入 Teambition，没有邀请成员、创建 Agent 或扫描任务。团队入口截图和跨重启持久状态仍未验，页面当前展示的是本机工具、项目和会话能力。

## 2026-12-02 · 团队入口修正后的最终安装

- 修正提交 `2d19ca7` 已通过 GitHub 三平台质量门 [46725251615](https://github.com/SophiaData/AgentTerm/actions/runs/46725251615)。Windows x64 制品运行 [46728085265](https://github.com/SophiaData/AgentTerm/actions/runs/46728085265) 成功，NSIS SHA-256 为 `11E27A900F8E60485547B8014731CE37ED2F85760025A33022D507FC77F6FEF9`，npm 包 SHA-256 为 `A0FA4CE41F5DC969FC024DBC97EAC4BCDF65BA9A2991814C4CE6EBD383636BAE`。
- 最终安装路径为 `E:/AgentTerm/app-2d19ca7`，旧版回退目录为 `E:/AgentTerm/rollback-645fa9f-before-2d19ca7`。进程 PID 16768 路径与安装版本一致，桌面和开始菜单快捷方式均已切换。接单探针只读回进程和窗口身份，团队入口点击没有产生任务、扫描或审批副作用。团队截图和跨重启恢复仍未验。

## 2026-12-02 · 设置工作区第三批安装

- 第三批提交 `338d20a` 的 Ubuntu、Windows 质量 job 已成功，macOS job仍在GitHub runner排队。Windows打包运行 [46735526418](https://github.com/SophiaData/AgentTerm/actions/runs/46735526418) 成功，NSIS SHA-256为 `E0BFAC1344318CE3C896DB323BB4060799EDD7BCEB5942D3FC01CF3A2C2FF5B8`。npm制品下载时GitHub制品存储返回503配额错误，本轮未把npm包写成已交付。
- NSIS已安装到 `E:/AgentTerm/app-338d20a`，旧版保留在 `E:/AgentTerm/rollback-2d19ca7-before-338d20a`，进程和快捷方式均已切换。原生接单探针回读进程身份和无审批弹窗，但控件白名单不含设置页，控件列表为空，不计设置视觉验收。
- 本轮没有真实写入Teambition、没有创建任务、邀请成员或执行扫描。设置页面的Windows截图、重启持久性、macOS质量门和npm包下载仍未验。
- 第三批质量门运行 `46733519771` 的 Ubuntu 与 Windows job 成功，macOS job因长时间runner排队后被取消。该取消来自GitHub runner调度，不能计作macOS代码失败，也不能计作三平台全量通过。

## 2026-12-01 · Multica全量源码阅读（非测试或产品验收）

- 本批增量：mutation/wakeup两分册已收回并由主线程核对冻结摘要、24份源文件原始SHA及固定Git内容、行段合法性和pending为空；12/18/1908与12/34/3417分别为文件/记录/唯一正文行，非全仓新增或全文覆盖。主线程新增12份外围参考及7份目标文件的行段记录，参考内容与固定Git基线一致；20份此前涉及产品源码摘要不变。仅资料核对，尚未作本批增量独立cc审阅，前两次PASS不涵盖新增内容；产品/业务/浏览器/打包未运行，R0未整体完成。

- 本批文档收束：9份资料C1与链接检查通过，后补snapshot/client两文件工作树SHA及固定Git blob核对通过，20份涉及产品源码保持本轮起点摘要。cc首次清单门禁PASS，第二次REST/Decided新增差异门禁PASS，另一名子代理只读复核无阻塞；均只限文档表面，非R0结束/产品可用。非阻塞建议和未验范围保存在阅读backups下`alignment-plan-gate-result.md`、`alignment-plan-gate-delta-result.md`、`alignment-plan-peer-review.md`，未为消建议扩改。资料待提交；持久唤醒补读已派发，未收回不计覆盖。
- 本批新增[实施清单](multica-alignment-plan.md)，包含26项页面/功能、目标源码映射、阶段出口、12条真实验收路径及7类研究缺口。前后端原冻结交接文档和证据摘要已与status核对一致；前端补充11份正文/124段的SHA与行段检查通过，主账本仍551份/6183600字符且pending为空；20份涉及产品文件SHA未变，先行7份文档C1、C1自测5项和指定文档diff检查通过。最终9份资料检查及只读评审结果见上条，回执为`backups/multica-source-read-20261201/alignment-plan-selfcheck.json`。产品未改、未运行产品测试、未打包或替换；不能以清单存在宣称全仓参考闭合或全面达标。
- 审核补充12份（11正文＋1定位）/27条记录的原始SHA、固定Git blob和冻结文件一致；重复阅读引用95行单列，不计额外覆盖。主线程检查曾因错误假设“粗读无重叠、所有记录均正文”失败两次；按原证据schema修正检查后通过，未改证据或降低产品门禁。审核机制已并入P14/P22，完整调用方和外围依赖仍待读。
- 平台后补44份，实际查看参考文件累计108份，另有2份AgentTerm对应源码；新增恢复/退出/更新调用边界、runtime状态动作、表单/附件、协作和示例。108份参考与2份目标SHA、行段范围/无重叠、摘要计数核对PASS；指定文档`git diff --check`退出0，全文账本551份/6183600字符且pending为空。仅资料一致性和主线程自检，未运行产品/安装/业务操作、未增加全文ack，未作独立review；资料待提交。
- 用户最新允许粗读；后续采用全仓模块梳理和核心链精读，二者分开记证据。粗读的索引/检索/抽查不增加全文ack，测试正文阅读不计测试通过。第三组34/36份精读及两篇文档已通过固定HEAD、文件集合/SHA、连续偏移、主账本无重叠及文档证据核对，并归档为0271–0286。
- 固定`35b54a3`基线，主账本至0286已确认551个完整文本、6183600字符，pending为空；全量9403个文本、83510496字符未读完。用户允许本任务最高3并发，三轮支路217份保留reader；派发与未整合读数不计覆盖。主线程平台粗读独立保留文件/行段/SHA；所读浏览器侧栏越界用例、静态UI检查及构建脚本均未执行，不当作产品验证。
- 本次资料一致性检查退出0：平台粗读64个参考文件及2个AgentTerm对应文件SHA、行段边界/不重叠、全文账本551份/6183600字符、pending为空及模块索引计数一致；指定文档`git diff --check`退出0。范围仅阅读资料，不是产品测试或独立review；资料待提交。
- 本段补齐收件箱视图目录60个文本、通知偏好核心目录8个文本、服务端inbox目录12个文本及通知类型；前段适配器/daemon覆盖保留。完整范围见[阅读记录](multica-source-audit.md)，交互、数据流及对齐要求见[实现参考](multica-implementation-reference.md)。全量阅读结束前不进入实现；测试源码只读不计通过。主页面mock宽度/详情、虚拟列表假渲染、fake API/SQL计数和内存事件测试不算实际浏览器或数据库证据。
- 后补通知偏好handler、测试与SQL：按字段合并和跨工作区prompt规则已记录。其测试设计包含数据库持久回读，数据库缺失会skip；本轮未运行，不能计为实际持久验证。阅读文档已回读，账本偏移连续、无pending；这只验证资料一致性。
- 后补收件箱handler/SQL/10份测试、inboxread与指标、Agent权限入口。测试设计含DB回读、事务持锁、等时间分页与两类身份共享汇总；只读未运行。到期用SQL改时间、trim用手动Flush、guard单测fake Tx、handoff逆序顺序调用，均不作为实机或实际并发通过。
- 本段补齐handler主文件、私有项目关系测试、projectaccess及11份middleware实现/测试。Auth测试有Redis依赖与skip，Cloud多数用fake服务，workspace测试仅公开resolver且需DB；未运行，不作为鉴权/数据库/浏览器证据。两个resolver实际优先级不同已记录；主线程整合子代理资料不等于独立review。
- 后补三类Auth缓存及测试、集合/草稿24份与搜索索引/命令20份全文和设计资料。UI测试人工尺寸、内存IndexStore/FakeServer、Redis TTL读数断言不等于实际视觉/持久性/自然过期通过；本轮均未运行。第二组已校验无pending、44份SHA和文档表一致、偏移连续，主账本合并为0257–0270。
- 本轮只更新文档和阅读账本，未改产品代码、未运行Multica/AgentTerm测试、未打包替换或作达标验收。此前产品增量及其未验范围保留如下。

## 2026-12-01 · 统一创建与登记队列（开发中）

- 新建窗口先将请求持久保存到绑定来源的本机发件箱，后台借既有采集时钟登记Teambition。原每小时扫描、Issue查重、单占用及审批保持原路径。创建意图写入后只核对标记，重启/回执丢失不重复创建；前三轮后挂起，原名单不自动扩大。
- 相关前端3文件38项通过，含请求复用、跨重挂载恢复、已保存回执接回、身份冲突、10秒超时/迟到响应隔离、离线草稿、夜间不读外部、必填/存储失败、已占用时创建和转入同一交付详情。故意把重试改为新请求ID后 `reuses the original request` 失败退出1；原文件按SHA-256字节恢复，38项再次通过。类型、定向ESLint、Rust格式、15项模板契约和11份代码C1通过。新增5项Rust测试待CI执行，尚不计通过。
- 共享浏览器实际操作本机Multica手动/智能体创建、状态/父任务入口，未提交其空表单。AgentTerm真实React与合成IPC完成父任务选择、创建、同列表详情和返回焦点；占用仍为 `local-order`。旧表单/详情CSS覆盖、顶栏文字重叠已修；父任务保留选中标题并通过受控命令打开原单。740×565创建窗口截图 `E:/local-services/agentterm-create-740-verified.png` 已查看，登记详情正文与属性clientWidth/scrollWidth均660px。宽页修正图 `agentterm-submission-detail-wide-fixed-20261201.png` 已查看；旧错位截图不计视觉通过。Multica本轮截图与DOM状态不同步，不当创建窗口视觉通过依据；浏览器后台稳定等待失败时使用DOM触发，不能称原生鼠标验收。
- 尚未打包替换日常版；真实Teambition写入、Windows持久文件与创建全链路未验。主Agent串行自检，未作独立cc PASS，整体Multica对齐未完成。

## 2026-12-01 · 本地历史任务回看（开发验证）

- 本地任务结束占用后进入统一工作列表的“已结束”组，按原任务身份打开原计划、实际执行事件与登记产物；不暴露恢复或执行入口，不称验收通过。后端固定目录分页，跳过当前占用和受管单；身份异常、损坏、文件摘要不符时失败关闭或明确提示。账本历史读取不初始化、压缩或修复数据。
- `pnpm test -- src/LocalTaskHistory.test.tsx src/teambitionDelivery.test.tsx src/taskWorkbench.test.tsx src/App.dom.test.tsx`：最终63项通过。新增覆盖只读命令范围、原任务身份、项目归属、分页失败重试、迟到文档/文件/列表响应隔离和10秒超时；App整合验证已结束任务进入同一详情，返回焦点落原行。新App用例先后因定位到两个入口、夹具缺少扫描时间字段失败；限定导航范围并补齐后14项通过，未改弱产品行为断言。
- 去掉历史文档代次核对后，`rejects document identity` 预期失败退出1；恢复后SHA-256与原字节一致，63项回归通过。类型、定向ESLint、Rust格式、15项模板契约和11份代码的C1字节检查通过。最初直接调用不正确的Python测试文件模式返回0 tests，未计入通过；改用仓库 `node scripts/contract_tests.mjs` 得到15项实测。
- 共享浏览器以真实React与合成IPC操作历史列表、详情、文件预览和返回，返回焦点为原 `local:10:history-order`，当前合成占用不变。宽页正文clientWidth/scrollWidth均1215px；740×565容器正文两者均660px，滚动可见属性与执行记录。截图已查看：`E:/local-services/agentterm-local-history-wide-20261201.png`、`E:/local-services/agentterm-local-history-740-20261201.png`。元素截图因后台稳定等待超时，随后用同一共享页面的裁切截图成功；不冒称原生Windows鼠标验收。
- 新增5项Rust回归涵盖分页/损坏/身份伪装、重复代次、缺账本、重启只读/产物摘要、接近压缩阈值不改账本。`985a5e4` 的 [CI46584393096](https://github.com/SophiaData/AgentTerm/actions/runs/46584393096) 中 Windows、macOS成功；Windows日志逐项确认5项通过，前端297项、Rust桌面281项、TUI18项通过，17个ignored不计通过。Ubuntu在既有讨论并发用例失败：一次发送等候设置锁超过160ms，返回“接单设置正在更新”。本次保留两次并发都成功且只落一条的原断言，改为同次讨论锁共用1秒有界竞争预算，其他I/O错误立即返回；新增250ms短竞争保存成功及持续占用超时不写记录的回归。修复提交 `c7fdbcc` 的 [CI46585120469](https://github.com/SophiaData/AgentTerm/actions/runs/46585120469) 三端均成功；Ubuntu日志逐项核对5项历史及两项讨论锁回归通过（前端297、桌面Rust283 passed/4 ignored、TUI20）。
- 主Agent自检，未作独立cc PASS；尚未打包或替换日常版，Windows历史页与真实任务只读验收未完成，整体对齐仍未达标。

## 2026-12-01 · 本地任务进入统一工作视图（开发中）

- 在本机 Multica 再次实际操作全部任务、任务预览、同一个新建入口的智能体/手动切换；创建均取消。当前增量将本地占用任务纳入接单列表、收件箱、项目筛选与同页详情，保留原任务编号和占用代次。属性与运行记录位于右栏，任务说明、工作项和实际事件连续展示。
- `pnpm test -- src/TaskWorkbench.test.tsx src/TeambitionDelivery.test.tsx src/App.dom.test.tsx`：54 项通过，含本地任务定位、筛选/返回、同 ID 不同代次的旧页拦截及保存后进入实际创建任务。原生恢复/结束命令仍使用原 taskId、generation 和 expectedRevision 校验，未代点现有任务。后续补充离开详情后的异步回执：动作结束仍刷新共享列表，定向本地任务回归 26 项通过；首次用例在动态 IPC 发出前断言，改为等实际调用发出后卸载组件，仍核对准确身份和调用次数。
- 后端只给占用快照补充 taskId、generation、projectId 和已有计划负责人。既有只读快照回归增加同身份与账本不变断言；`3992a63` 的 CI 46580086686 在类型检查发现新增用例误用了 Playwright 的 `exact` 参数；Testing Library 字符串 name 本身精确匹配，移除无效选项，类型检查与 26 项本地任务回归通过。下一轮 46580460416 因同一行的格式检查失败，格式修正后由 `a0b40eb` CI 验证。前端类型和定向 ESLint、Rust 格式检查通过。
- 宽窗浏览器预览使用真实 React + 合成 IPC，已查看 `E:/local-services/.playwright-mcp/agentterm-local-detail-final-20261201.png`；详情宽 2215px、scrollWidth 2215px，正文标题回读 y=89。该证据不代表 Windows 安装版或真实本地任务操作验收。740×565 容器滚动到属性并查看截图 `agentterm-local-detail-740-20261201.png`；正文 clientWidth/scrollWidth 均为 660px，隐藏/显示属性回读通过。故意去掉占用代次校验后，`prevents an old detail` 按预期失败退出 1；按 SHA-256 验证字节恢复后 54 项回归重新通过。`a0b40eb` 的 [三端 CI 46580777737](https://github.com/SophiaData/AgentTerm/actions/runs/46580777737) 已成功；Windows 日志确认占用身份回归通过，桌面 Rust 276 passed / 17 ignored，TUI 18 passed。ignored 仍为未执行探针。
- 此次仅纳入当前占用的本地任务，历史本地任务浏览、统一讨论/创建/派发与团队功能仍待后续；全面对齐未完成，未打包、未替换日常版。

## 2026-12-01 · 接单任务讨论（开发验证，非整体验收）

- 实现本机持久化留言、卡片内回复、按任务保留草稿、错误/超时重试，以及单次执行的讨论输入快照。现有审批和工作流仍使用原协议，评论不会派工或放行生产。数据约定见 [任务讨论](teambition-delivery.md#任务讨论源码实现日常安装版待更新)。
- `pnpm test -- src/DeliveryDiscussion.test.tsx src/TeambitionDelivery.test.tsx src/App.dom.test.tsx`：38 项通过；覆盖保存回执丢失后的同请求重试、并发点击、迟到回执不串任务、来源切换、读取失败保留草稿、IME、10 秒 IPC 超时、按轮次筛选讨论，以及迟到发送回执不得覆盖更新的执行快照。补充组件卸载后恢复草稿/未确认请求、已落盘则不重发、草稿存储损坏或配额满则不发送、恢复请求的任务绑定校验。旧详情回归仅增加独立讨论读取的空记录桩及按事件名路由通知，保留审批/夜间/占用断言。
- 变异检查把失败重试改成新请求 ID，`retains a failed send` 按预期失败、退出 1；恢复后 SHA-256 字节一致。新增 6 项 Rust 回归覆盖重启读回、幂等、短锁、来源/回复校验、并发重复请求、不可读记录和执行前快照；`3ca2d5f` 的 [三端 CI 46574980057](https://github.com/SophiaData/AgentTerm/actions/runs/46574980057) 全部成功，Windows 作业逐项读回这 6 项通过（Rust 桌面总计 276 passed / 17 ignored；ignored 的历史实机探针不计本轮通过）。`6b5302d` 的快照竞态与样式修正 [三端 CI 46575711482](https://github.com/SophiaData/AgentTerm/actions/runs/46575711482) 也已成功；随后增加的草稿持久化与恢复回复入口由 `47bb26e` 的 [三端 CI 46576911522](https://github.com/SophiaData/AgentTerm/actions/runs/46576911522) 验证，三个作业均成功。
- 浏览器以真实 React + 合成 IPC 操作卡片内回复、回执丢失后重试、任务切换和草稿返回：重试后原卡片只有一条回复，另一任务草稿为空，返回保留原文。点击使用程序触发，不能算 Windows 原生鼠标验收。740×565 固定容器内联回复框宽与 scrollWidth 均 610px；同尺寸截图已查看：`E:/local-services/.playwright-mcp/agentterm-discussion-inline-740-20261201.png`。最终宽页 `agentterm-discussion-final-wide-20261201.png` 已查看，评论框宽与 scrollWidth 均 1054px；已修旧表单双边框、收紧输入高度并弱化已结束任务的进度卡。另通过真实浏览器重载验证合成失败请求的原文和同一请求 ID 恢复，重试成功后本机草稿清空；这是 Web 存储回读，不替代 Windows WebView 应用退出重启验收。
- 本地类型、改动文件 ESLint、项目契约检查已通过。恢复回复的父留言不可读时仍显示原文和重读入口，新增回归覆盖此失败态。浏览器预览仍为真实 React 加合成 IPC，不代表 Windows 原生文件写入或真实 Agent 消费讨论已经验收。日常版仍为 `a85c488`，本轮未打包或替换。

## 2026-12-01 · Multica 实机操作后的连续详情改版（开发中，非整体验收）

- 先通过共享浏览器实际操作本机 Multica 的 GIIK-3 任务、单次完整日志及搜索、状态/负责人选择器、手动/Agent 创建、团队/运行时/小队、自动化时间表/Webhook、聊天、收件箱和项目创建。创建表单均取消，没有发消息、运行 Agent 或改任务。参见 [对照基线和完整差距](multica-parity.md)。
- 当前日常进程读回 `E:/AgentTerm/app-a85c488/agentterm.exe`。该版已安装但用户否定视觉结果。本轮代码尚未打包或替换，先前 Windows 安装记录均不证明本轮或全面复刻达标。
- 本轮详情为连续正文、方案/工作项、实际回执动态和全高右栏。顶部常驻返回、更多和属性开关；查单/扫描/相邻任务进入更多菜单，来源与提交放右栏。执行记录以任务 ID 与步骤/轮次绑定，搜索结果和 SHA 来自原回执；没有伪造费用、耗时、工具调用或评论。
- 前端定向回归 `pnpm test -- src/TeambitionDelivery.test.tsx src/App.dom.test.tsx`：26 项通过。保留原方案版本/测试 SHA、夜间、占用与错误校验；新增按次记录、刷新不串记录、搜索、收件箱、属性开关与菜单退出焦点的断言。故意移除历史轮次选择后，`opens the exact run` 在失败摘要断言处失败（退出 1）；按 SHA-256 核对原文件字节恢复，再跑 26 项通过。
- 共享浏览器加载真实 React 组件与合成 IPC，核对同尺寸 2560×1215 的正文、属性、字号和动态卡片；查单返回、J/K、运行搜索与 Escape 返回已操作。原生 dialog 的 Tab 可离开网页进入浏览器控件，但未聚焦底层任务控件，Escape 关闭记录后返回触发按钮。jsdom 的 dialog polyfill 不作为原生模态证据。
- 浏览器后台模式下 resize 与截图出现时序不一致，因此窄布局采用明确的 740×565 容器并回读尺寸：正文宽与 scrollWidth 均为 660，没有横向溢出，属性排在正文下方。此项是合成容器核对，不是 Windows 原生窄窗验收。截图在 `E:/local-services/.playwright-mcp/agentterm-detail-container-740-20261201.png`，同尺寸初版在 `agentterm-continuous-detail-20261201.png`，参考在 `multica-detail-reference-20261201.png`。
- 产品提交 `68a4df7` 已推送到草稿 PR #117，[三端质量门 46571179018](https://github.com/SophiaData/AgentTerm/actions/runs/46571179018) 的 Windows、macOS、Ubuntu 作业与 workflow 均成功；尚未触发打包。类型检查、改动文件 ESLint、15 项模板契约及 11 份文件字节机械检查均退出 0。最终宽图为 `E:/local-services/.playwright-mcp/agentterm-detail-wide-20261201.png`，窄容器滚动到属性的截图为 `agentterm-detail-properties-740-20261201.png`。
- 当前仍缺持久化评论、统一任务身份/入口、团队/小队、完整工具日志与统一自动化。主 Agent 自检只覆盖本次差异，未作独立 cc PASS 或全面产品验收结论。旧 PRD 将 CLI 作为任务首页、限定自动化只能由 Agent 创建，与当前指示冲突；本轮已同步当前产品方向，已有 CLI 能力继续保留。

## 2026-12-01 · 前一版整页详情与接单操作修正（已安装，视觉未获认可）

- 通过共享浏览器实看本机 Multica 的任务详情、团队列表、自动化创建表单及执行日志入口。AgentTerm 此次改动集中在接单页：任务正文与属性双栏，返回队列保留筛选和焦点；查单与扫描在详情顶部可用；窄窗将属性和日志排到正文下方。
- 待接任务行显示实际占用者和“未接单”，有匹配任务的分组才显示。清理接单样式重复覆盖和旧 `data-inspector` 规则，显式隐藏非当前页面，避免隐藏列表参与布局和键盘导航。
- 本地 `TeambitionDelivery.test.tsx` 与 `App.dom.test.tsx` 合计 24 项通过，类型检查、改动文件 ESLint、模板元数据核对通过。既有测试按整页导航更新，仍验证方案版本/测试 SHA 绑定、夜间禁用、查单、筛选、刷新保持任务与证据页、J/K 和返回焦点。
- 浏览器预览使用合成 IPC；宽窗详情和 740×565 容器的属性/日志可见且无横向溢出。共享浏览器视口调整曾只改变截图裁切尺寸，故窄窗先以明确容器尺寸测量，不能称原生窗口通过。后续安装版为 `a85c488`，用户明确指出界面仍不符合 Multica 参考，不能将安装当成产品验收。
- Multica 的团队管理、Webhook、自动化模板和完整日志交互不由这次接单布局改动覆盖，不能宣称功能已全面复刻。

## 2026-12-01 · 接单工作台布局与操作

- 本机 Multica `/giikin/issues` 实测左侧应用导航 56px、工作栏 280px、顶部 48px、任务行 36px。预览从右侧打开，上一项和下一项在同一列表内切换。AgentTerm 采用相同的页面层级和操作顺序。工作栏宽度随窗口变化，顶部以任务搜索、状态筛选、列表与看板切换、查单和扫描为主。
- AgentTerm 宽窗实测使用 36px 任务行和浮动详情。窄窗可通过「工作」展开视图和项目，详情占满任务区并保留顶部工具栏。列表按实际状态分组且可折叠，看板沿用同一队列。项目筛选覆盖队列中尚未启动的任务，切回本地任务前后保留当前详情与证据页。
- 用合成 Tauri 响应在浏览器核对 4 张任务。验证打开详情、相邻任务切换、关闭后焦点返回、项目筛选、状态看板和 740×565 下无横向溢出。交付入口和审批仍按真实任务版本校验。

## 2026-12-01 · 接单工作台 Windows 实机安装验收

- 产品实现提交 `8810144` 完成 Multica 对照布局、三栏任务壳、项目/状态导航、列表与看板、浮动详情和结构回归。打包/证据收口提交为 `acbab6b`，Windows 包绑定该提交。`acbab6b` 含一处 Rust 测试签名修正，`02fd28d` 补了 `K` 键测试，均未改变运行时代码；其余收口提交只更新文档，已安装包未变。当前 HEAD `69137ab` 的最后一次全三端质量门为 `46521575062`，产品提交 `acbab6b` 的质量门 `46487066142` 也已完成通过。
- Windows 打包 workflow `46487776388` 成功。NSIS 归档 SHA-256 为 `e5b321d9b74b02e0c23d1ece30be9063855e8cfbc6dbc54b10c776ccb91537b4`，npm 归档 SHA-256 为 `246608275e8ced071a15003b7b3c01ef1b2f3a254aee8c5e8b540ec998ff40d3`。安装器退出码 0，目标目录为 `E:/AgentTerm/app-acbab6b`。
- 桌面和开始菜单快捷方式均指向 `E:/AgentTerm/app-acbab6b/agentterm.exe`。从新版 EXE 启动后 PID 16132 响应正常，进程摘要为 `320c408ae7cfd3897a2fd10df2d29c4dbd60afef24c3ddf36ad18b95e65a5b30`。旧 `39d2fbf` 目录仍保留回退。
- Windows UI Automation 实测打开「任务与接单」、真实 `dwd_ord_order_info_hourly` / Issue `#88`，核对工作区内的 rail、工作导航、任务主区、列表行、浮动详情、方案/执行记录导航、项目筛选和「等待本机执行位」提示。实测宽窗 1330×820、列表和详情截图，以及窄窗 740×565 详情截图均保存在 `E:/AgentTerm-packages/20261201-acbab6b/`。
- 安装后 `agentterm-main-task-ledger.log`、`agentterm-projects.json`、`agentterm-session-history.json`、`agentterm-scheduled-tasks.json`、接单配置、接单状态和接单采集文件的 SHA-256 已记录在 `data-after.json`。当前证据目录没有独立的安装前哈希，`data-after.json` 的 `Before` 字段为空，因此本轮只确认安装后回读存在，未以该文件单独证明前后摘要一致。真实 #88 仍排队，未推进开工/上线审批，未发布生产。
- 当前 Windows 运行态有一个恢复后的 DeepSeek Harness 子进程。Claude 会话已按旧版正常收尾并保留可接续记录。日常应用和旧版本均未删除。
- 最终源码收口后本机 E: 盘空间不足，后续一次完整 pnpm check 的 Rust 编译阶段报 os error 112。此前 acbab6b 本地全量门禁已通过，产品等价质量门 `46507645875` 的三端 CI 全量门禁已通过。

## 2026-11-30 · 接单工作台分组、搜索与详情

- 本机 Multica 任务列表实测行高 36px。AgentTerm 的宽窗紧凑列表为 38px，按真实任务状态分为待处理、进行中、待接单和已结束。搜索匹配标题、GitHub Issue 编号或任务 ID，可与状态筛选组合。已点开的详情在刷新与返回本地任务后保留选择。
- 详情保留原单、GitHub Issue 和所属会话入口，按阶段显示本机执行情况、下一步与版本，分开呈现原单描述、方案与验收、执行记录。开工与上线继续使用原有任务版本校验与 Windows 确认。CLI 安装状态来自本机检测，运行状态来自当前任务的执行记录。
- 定向回归共 51 项。共享浏览器使用合成 Tauri IPC 检查了 17 张任务的滚动、上一项与下一项、执行记录、查单返回、Issue 搜索和 720×520 的详情导航。队列插入一张优先任务后，原任务预览和已打开的执行记录仍保留。

## 2026-11-30 · 接单工作台最终 Windows 实机验收

- 最终产品提交 `39d2fbf` 通过 Windows、macOS 和 Ubuntu 的[质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46428961762)。Ubuntu 首次安装依赖时遇到镜像 503，重跑通过。[Windows 打包](https://github.com/SophiaData/AgentTerm/actions/runs/46428953857)的 NSIS 与 npm 制品均核对归档 SHA-256。
- 桌面与开始菜单指向 `E:/AgentTerm/app-39d2fbf/agentterm.exe`，安装退出码 0，从桌面启动后核对了进程路径和 EXE 摘要。新 EXE 对比便携包只有 3 字节 NSIS 标记差异。旧版仍可回退。项目、定时任务、任务账本和接单配置与安装前字节一致，接单快照和登记状态已随真实扫描更新，会话历史追加了关闭与接续记录。
- Windows 实机在 1330×820 与 740×565 核对任务列表、详情、搜索、筛选、清除筛选、方案和执行记录入口，以及去本地任务后返回同一详情。实机打开结束安排确认后取消，账本摘要一致。真实查单和复扫均读到同一张 #88，仍在排队，当前本地任务仍待核实。
- 旧版已保存 Claude Code 会话退出事件，随后只结束了滞留的应用外壳。新版从相同的历史行接续，子进程参数与原会话标识完全一致。未发送新提示。
- 开工、上线的版本绑定与单任务占用由当前提交回归覆盖。实机数据为一张真实排队工单，未推进 #88 的两次审批，未发布生产。多任务切换和队列重排由 17 张合成任务验收。实机截图、安装摘要和验收回执在 `E:/AgentTerm-packages/20261130-39d2fbf/`。

## 2026-11-30 · 接单队列与任务详情

- 参考 [Multica 的侧边预览](https://github.com/multica-ai/multica/blob/e491411a37875a182e7736cc65e19bb10f55dbc1/packages/views/issues/components/issue-peek.tsx) 的信息层级。接单工作区左侧集中显示本机占用和队列，右侧优先显示当前任务或第一张待接任务，排队原因包含实际占用者。恢复入口进入原本地任务页，保留原有人工确认。
- 宽窗直接展示详情，窄窗点选任务后切换详情，返回时把键盘焦点交回队列标题。方案、执行记录和原单仍从任务详情进入。前端改变显示顺序和导航，审批请求继续绑定现有任务版本、方案摘要或 Git 提交。

## 2026-11-30 · 接单主工作区

- 参考 Multica `e491411` 的任务列表、按需预览和详情布局，在现有 AgentTerm 主工作区实现。功能入口在左侧导航，首屏不展开任务详情，队列按任务、状态和 GitHub Issue 对齐。设置和查单从工具栏进入。
- 本地定向回归 36 项通过，覆盖任务选择与关闭、历史运行记录、扫描失败保留队列、首次配置、审批绑定方案版本及提交。浏览器用合成响应渲染实际 React 组件，1100×720 下列表与详情可并列，720×520 下切到独立详情且无横向溢出，查单与设置可打开并返回。
- 产品提交 `9aa8316` 的 Windows、Ubuntu、macOS [质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46397426552) 通过。[Windows 构建](https://github.com/SophiaData/AgentTerm/actions/runs/46397414071) 的两个制品 ZIP 摘要匹配。NSIS 安装退出 0，桌面和开始菜单快捷方式均指向新版，旧程序保留。
- Windows 日常版从桌面快捷方式启动后，实测打开接单主区、点开真实 #88、返回队列、查看本地占用任务、打开接单设置和立即扫描。复扫留存 1 条试运行子任务，GitHub 回读仍为同一个打开的 #88。查单可从真实原任务 ID 再次进入 #88。输错 ID 显示错误并保留队列，重新读取后恢复。
- 原手动任务记录、占用账本、接单配置、项目、会话历史和定时任务摘要一致。原任务处于重启后待核实，#88 仍在排队。现版没有在真实 #88 上进入开工或上线审批。原生截图及读回证据位于 `E:/AgentTerm-packages/20261130-9aa8316/`。

## 2026-11-30 · 接单界面与日常状态修复

- 旧日常版 `1f832db` 的接单配置、扫描快照和交付状态文件均不存在。工作台在同一主账本中已有本地手动任务预留。对已登记的 Teambition 项目按实际 API 分页核对，57 项为本人未完成子任务，另有指定的顶层任务通过查单确认。
- 新界面提供首次只读预览、按链接诊断、同小时立即扫描、原 Issue 链接、当前任务占用和独立本地任务页。前端定向回归 34 项通过。`ddf6941` 通过 Windows、macOS、Ubuntu 的[完整质量检查](https://github.com/SophiaData/AgentTerm/actions/runs/46383591822)。
- Windows 原生设置页保存只读来源后，扫到 57 张合格子任务，均匹配唯一 Issue。原单链接查找正确显示父任务原因。正常界面能切回本地任务，读到重启前的预留。自动模式启用弹窗取消时配置摘要保持一致。确认后仅启用一张真实子任务，原生暂停与恢复也已验证。
- `ddf6941` 的 Windows 安装包已核对归档摘要并实机安装。桌面和开始菜单指向新版本，旧程序保留。安装后从桌面打开并复扫，队列保持一张真实子任务，匹配唯一的原 Issue。Issue 保持打开并带 AgentTerm 归属标记。原手动任务与账本字节一致，因此该子任务仍在排队。 [Windows 构建 46383586913](https://github.com/SophiaData/AgentTerm/actions/runs/46383586913)
- 当前安装版的原生界面显示无效任务 ID 错误并保留队列。当前产品代码的隔离 Windows 回归用真实 Teambition 和 GitHub 验证了传输失败后同小时补查，复用 #96、#97；另一次隔离运行实际领取合成 A 并调用本机 Codex 制定方案，B 保持排队。安装版断网 UI 探针的启动命令被自动策略拒绝。真实子任务尚未进入计划及后续审批，正式放量与生产发布尚未执行。
- Windows 受管 CLI 新一轮实测通过。Claude Code、Codex、DSH 均利用本机已有配置返回合法结果，退出码均为 0。验收任务未触发重新登录。
- 本机证据目录为 `E:/AgentTerm-packages/20261130-ddf6941/`，包括 `installation.json`、`acceptance.json`、`final-live-state.json`、`agentterm-intake.png` 和 `network-regression-isolated.txt`。

## 2026-11-30 · Windows 日常版安装

- 按用户要求用 [构建 46337887936](https://github.com/SophiaData/AgentTerm/actions/runs/46337887936) 的安装包切换日常版。安装包对应 `1f832db`，相对功能分支 `965fec3` 只有测试与文档差异。GitHub 归档 SHA-256 校验通过，NSIS 安装退出 0，目标为 `E:/AgentTerm/app-1f832db`。安装 EXE 相对受控验收的便携 EXE 只有 3 字节安装器标记差异。
- 桌面和开始菜单入口已指向新版。从桌面启动后的 Windows 原生界面可打开「任务记录」中的「Teambition 接单」，显示「接单尚未启用」，主任务账本为空闲。项目、计划、历史及账本文件的摘要与安装前一致。旧版程序、快捷方式和安装登记已备份。
- 本机回执为 `E:/AgentTerm-packages/20261130-1f832db/installation.json` 和 `installed-ui.json`。

## 2026-11-30 · Teambition 接单交付候选

- 实际 Windows Teambition CLI `0.3.3` 在指定项目返回正确的当前执行人标识，并核对了分页、父任务 ID、未完成和归档状态字段。实际 GitHub CLI 查到目标私有仓库的已关闭 Issue，写入语义由联测验证。
- Codex `0.172.0` 的真实无工具调用取得 `turn.completed` 和结构化终态。DSH `0.2.2-rc.5` 真实只读无审批探针退出 0 并返回预期载荷。Claude Code `2.1.332` 的 Windows 参数对照显示，只增加 `--restricted` 即从结构化成功回执变为退出 1 并提示登录。移除该参数后沿用本机模型配置，保留 `--safe-mode`、空工具列表和空 MCP 配置。
- 修复后的 Windows Job Object 入口实测，Claude Code 使用现有本机配置生成了含前后端工作项的合法方案，独立复核已通过测试的 `5bab26d69004bc672d7914ad89c8e6341a4df146`，两条总验收项均有记录。同一入口运行三个真实 CLI，Claude Code、Codex、DSH 均退出 0 且结构化载荷通过校验。本机记录为 `claude-role-probe.json`、`claude-local-role-verified.txt` 和 `native-agent-contract-after-claude-fix.txt`。
- 实际 Windows 合成仓库串行完成 Claude Code 方案、Codex 后端、DSH 前端、自动化测试、Claude Code 独立复核、集成测试。前端沿用已确认方案及后端提交，核对两份文件字节，两次测试退出码都为 0，复核和测试绑定 `8d7e5c8c3d796fea55d7642c2a66320a9e94c941`。该联测用测试回执确认方案，真实原生审批另见下方。证据为 `claude-development-handoff.json`。
- Windows Hello 可用性回执为 `DeviceNotPresent`。版本审批改用 AgentTerm 的原生 Windows 确认框，默认取消，依赖实际交互桌面。过时版本的拒绝由 Rust 回归验证。
- 已跑的本地定向 Rust 早期回归覆盖北京时间、丢 Issue 回执、已关闭 Issue、两单争占、方案与提交审批、三轮挂起、进程身份、协议校验和真实临时 Git 仓库复用提交。最终分支 CI 与实机验收另记。
- 首轮三端 CI `46293937014` 失败。Linux/macOS 发现平台分支的 Clippy 问题，Windows 发现派发前停止请求的回执回归。已做针对修复并复跑失败用例。
- Windows 实机用合成 Teambition 原单及两个子单，接单首次创建 GitHub Issue，复用预置已关闭 Issue。第一次扫描接回时 `gh` 子进程残留触发拦截；继续核实后仍为同一 Issue、同一占用代次，Claude 替代角色完成方案，第二单仍排队。联测注入北京时间，外部服务与 CLI 使用实机真实连接。
- Windows 构建 `46299499125` 的便携包已核对 GitHub artifact SHA-256。原生窗口分别验证开工和上线弹框可取消，状态文件字节保持一致；确认后分别记录方案摘要和最终提交，由定向原生控件操作联测合成任务。
- 合成 A 的真实 Codex 开发、自动化检查、独立 DSH 复核及集成测试绑定同一 Git 提交，结果回写到同一 Issue。DSH 前两轮返回结构不符合复核清单，第三轮通过。前置检出曾因 Git for Windows 的 `\\?\` 路径失败，修复后沿原 SHA 接回，原失败回执保留且没有计入 Python 检查。
- 合成 A 的同版证据提交 `5bab26d69004bc672d7914ad89c8e6341a4df146`，Issue #97 只有一条交付回写。Windows 原生合成发布回执保存后账本回到 `idle`。实际部署始终由操作人完成，联测未改 DataWorks。
- 合成 B 接到不同占用代次并继承原已关闭 #96。真实 Python 自动化命令退出 23，按标记只退回 `build-backend`。含首次共三轮结束后挂起，再触发同一调度仍无第四轮，也无上线审批。定向验收测试此前把预期错写为三次测试进程退出，修正为核对实际超限的步骤及真实非零退出回执。
- Windows 回执存于本机验收目录。阻断联测子进程的 Teambition 传输后没有推进扫描时段，恢复同一时段的真实网络后复用两张原 Issue。整机长时间离线仍未实测。
- 新增 Windows 进程回归，测试子进程实际启动后把测试时钟切到 23:00，确认进程已停止、原 SHA 保留、未产生测试通过回执。时钟切至次日 08:00 后重新验证同一提交并进到复核。工作台保存阶段时立即通知刷新，有挂起或待批任务时提供入口提示。
- Windows 补验运行测试退出后只保存回执、不推阶段的中断点。重新从磁盘载入状态，核实旧进程已退出，采用同一 SHA 的测试退出码及摘要，原尝试身份与次数保持。CLI 交接另用真实 Codex 完成后端，改配置由 DSH 接同一方案的前端项，以后端提交为父提交，核对两份文件的实际字节。首轮 DSH 回执自验条数不匹配，明确格式后通过。
- 新增 Windows 强制退出回归，在独立 Git 仓库分别终止正在跑测试和刚保存测试回执的协调进程。原进程均已退出，第二张任务始终抢不到占用。缺回执时挂起，同一调度入口再次推进也没有启动新尝试。已落盘的退出码 0 在重新载入后归入原尝试，继续到复核，Git SHA 与测试命令一致。交付定向回归 12 项通过，11 个联测或夹具用例按原设定单独运行。本机记录为 `windows-real-crash-recovery.txt`。
- 整点读取与串行执行分开后，用 Windows 真实 Teambition API 验证：占用任务锁期间在注入的 11:00 完成读取并保存独立快照，交付状态未被改写。同小时再次唤醒无重复读取，注入 23:00 后停止读取。真实日常时钟的值守证据单独记录。
- 2026-11-30 11:17–11:19 北京时间，Windows 产品采集和 Issue 匹配入口对全量接单范围做只读预览。采集 57 张合格子任务，每张恰好对应一个 Issue，含已关闭的合成 #96。本机 `native-intake-production-preview.json` 只保留数量、时间和两张合成 Issue 的编号。预览未领取任务或变更线上状态。
- 使用候选 `d986d2f` 验证 Windows 自然 08:00 跨界。07:59:31 没有读取快照，原状态未变。08:00:07 保存两张合成子单，08:00:17 完成 Issue 核对，#96 仍关闭且 B 保留挂起。08:00:18 日常应用复原。随后阻断候选进程的代理并重启，08:03 在同一时段补查，Issue 编号和挂起状态均保持。
- 修复版 `1f832db` 的 [Windows 构建 46337887936](https://github.com/SophiaData/AgentTerm/actions/runs/46337887936) 下载后按 GitHub artifact SHA-256 校验。真实 Windows 时间 10:01 阻断候选进程网络，10:02 重启完成同小时补查，#97、已关闭 #96 和原挂起状态均保持。日常应用及其数据已恢复。相同产品代码的 [三端完整质量门 46338077358](https://github.com/SophiaData/AgentTerm/actions/runs/46338077358) 通过。
- 对合成的已关闭 #96 走真实 GitHub 交接。归属标记从缺失变成已保存，仍为同一关闭 Issue。最新旧脚本的反向 dry-run 识别标记并跳过，不调用 Teambition 状态修改。
- Linux 质量门 `46302294775` 暴露既有 DSH 重试用例在首个发送回执前寻找「发送」。用例改为等待按钮重新可用，再断言确实发送两次、草稿和附件在成功后清空。产品 DSH 发送逻辑保持原样。

## 2026-11-30 · 当前提交接单闭环复验

- 最终提交 `a12464c` 的本地 Rust 交付回归为 12 passed、0 failed，包含受控北京时间 23:00 停止真实 Windows 子进程和次日 08:00 以同一提交接回。此前按 `--exact --ignored` 的两次 0 tests 空跑没有计入证据。该提交的 GitHub 三端质量门为 `46357977365`，Windows、macOS、Ubuntu 均通过。
- 当前提交真实 Windows CLI 合同通过，Claude Code、Codex、DSH 均退出码 0 且结构化回执通过。Claude Code 方案和独立复核分别真实执行，当前固定测试提交的方案包含前后端工作项，复核通过，真实多 Agent 串行交付复跑为 Claude Code → Codex → DSH → 自动化测试 → Claude Code 复核 → 集成测试，单元和集成测试均为 0，全部绑定同一提交。
- Teambition 重放使用真实 `高廷凯` 身份和真实 `gtk96/dw-modeling-template` Issue，只把本地账本、工作树和数据目录放入临时隔离目录。A 的 taskId 重新核对为 #97，B 复用已关闭 #96，模拟 A 的 Issue 创建回执丢失后仍找回同一 Issue。下一整点复查保持同一占用代次，B 仍排队。回执为 `live-intake-replay.json`。
- 当前提交真实断线边界通过，子进程代理阻断时保留上次扫描时段，恢复同一时段后复用两张 Issue。工作台占用期间完成一次只读整点读取，同一时段不重复读取，23:00 不读取。真实全量只读预览得到 57 张合格子任务、57 张唯一 Issue、0 张重复、0 张缺失，未创建 Issue、未写任务状态、未领取工作台。#96 交接后仍关闭。
- 当前提交真实 GitHub 评论恢复通过，#97 的已有交付评论保持唯一，已有最终 SHA 恢复到待上线审批，第二次 tick 不改变状态。评论回执为 `github-report-replay.json`，线上评论 ID 保持 `7261279383`。
- 当前提交两项失败边界通过。B 的自动化测试退出码 23 按工作项退回，含首次最多三轮后挂起且没有第四次启动。协调进程强制退出后，缺回执保留原占用，已有回执只归入原尝试和同一 SHA。
- 现有旧同步脚本与隔离补丁 PR #98 的两个脚本逐文件摘要一致，旧脚本参与 AgentTerm Issue 查重但跳过 AgentTerm 子任务，反向入口要求旧标签、关闭状态和 taskId 同时匹配。GitHub 端未启用反向关单工作流。
- 受控时钟证据不等同于自然过夜值守，整机长期断网、自然 23:00 过夜和正式扩大 `onlyTaskIds` 之外的放量接单仍未验。DataWorks 仍由用户手动发布，当前验收未触碰生产。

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
