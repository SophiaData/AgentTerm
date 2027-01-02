# 任务 85：GitHub Issue 只读接入

- 负责人：高廷凯 / 任务 85 执行代理
- 分支：`feat/task85-github-issue-intake-20270102`
- 基线：`origin/main` `23cc117cfda85cae6455be475eb680a4f32d1680`（任务 84 / PR #268 合入后）
- 状态：PR #269 待合并、未发布。
- 修改范围：GitHub Issue 只读读取与引用/响应校验，外部来源绑定与导入契约，runtime、账本与任务文档锁兼容扩展，前端任务工作台预览/确认入口，合成 `gh` 回归夹具及对应文档。
- 共享资源：无生产库、真实 GitHub 账号、真实仓库、发布或部署资源占用。GitHub 访问只允许固定 host 的只读 Issue GET。

## 产品目标

在 Teambition 来源之外补上首个可验证的外部任务只读接入：从本机既有 GitHub CLI 读取单个 GitHub Issue，在任务工作台只读预览，由用户填写工作范围并显式确认后，导入为排障计划草稿及来源绑定。预览不写账本或任务文档，确认时后端重新读取 Issue 并核对预览摘要，内容变化必须要求重新预览。

## 非目标

- 不实现评论、关闭、改标签或 assignee、建 PR、检出代码或任何 GitHub 写入。
- 不开放任意命令、host、URL、环境变量或原始 `gh` 请求参数。
- 不读取评论、附件外链、私有仓库内容以外的额外数据，不访问真实 GitHub 账号或生产数据。
- 不自动启动 CLI、查询业务数据或以 Issue 内容作为执行指令、授权或写回依据。
- 不自动合并或发布。

## 安全与数据边界

- 后端仅通过无 shell 的受控 `gh api --method GET` 读取 `github.com` 单个 Issue，使用用户现有 `gh` 配置，不查看、复制、保存或输出 token、Authorization、Cookie。
- 引用仅接受严格规范化的 `owner/repo#number`，拒绝任意 host、URL、query、fragment、userinfo、路径注入、非法字符/长度、PR 与越界编号。
- `gh` 调用设置超时、2 MiB stdout 上限、独立有界 stderr 读取和不落原文的错误分类，并禁用 prompt、pager 与颜色。认证缺失、限流、网络、超时、畸形、超大输出、字段缺失或 PR 响应均失败关闭。
- 来源快照只保存有界且经过校验的 provider、host、规范 repository、issue 编号与稳定身份、标题、正文、state、labels、assignees、canonical `html_url`、时间与内容 SHA-256，不保存原始 stdout/stderr、环境或命令行。
- Issue 标题与正文是不可信外部数据，继续遵循项目现有红洗规则处理控制字符、隐藏/双向字符、危险链接和明显凭据样式。
- 确认导入只接收引用与预览摘要，后端重新 GET 并校验摘要。导入沿用既有 runtime→账本→文档锁、revision CAS、来源任务专用 ID、幂等和失败不留部分占用语义。
- 旧 Teambition 来源、普通计划和现有账本格式保持兼容；GitHub 特例通过清晰的联合来源与导入契约收敛。

## 实现结果

- 新增 `src-tauri/src/github_issue.rs`：严格解析 `owner/repo#number`，拒绝 URL、query、fragment、userinfo、路径注入、前导零和越界编号；生产解析只接受本机原生 `gh`/`gh.exe`，拒绝 `.cmd`/`.bat`。固定参数为无 shell 的 `api --method GET --hostname github.com /repos/{owner}/{repo}/issues/{number}`，继承用户既有 `gh` 配置，设置 prompt/pager/颜色禁用和 `GIT_TERMINAL_PROMPT=0`，关闭 stdin，超时 15 秒，stdout 最多 2 MiB、stderr 最多 64 KiB；认证、限流、网络、不存在、超时、输出上限、畸形响应和 PR 都收敛为固定用户消息，不保留或返回原文。
- GitHub 响应从 `repository_url` 严格解析唯一 `https://api.github.com/repos/{owner}/{repo}`，对请求仓库仅做 ASCII 大小写不敏感核对，再以响应规范大小写重新生成并逐字核对 `url`、`html_url`，返回和存储规范 reference/repository；拒绝额外路径、编码、尾斜杠、其他 host 与字段不一致。内容摘要哈希绑定规范化上游快照中的身份、标题、正文、状态、标签、人员、规范 URL 与时间；标题/正文在落盘前正规化换行、替换控制字符与隐藏/双向字符、移除危险链接 scheme，并复用核心凭据红洗规则。作者/仓库重命名不改变固定 `github.com` + `node_id` 派生的 `github-issue-plan:` 任务 ID。
- `task_process.rs` 新增独立有界捕获入口，保留原有调用行为；使用现有 Unix 进程组/Windows Job、超时与树清理能力返回独立有界 stdout/stderr。`task_document` 的 `TaskSourceIdentity` 改为向后兼容 Teambition/GitHub untagged 联合模型，Teambition variant 字段与顺序不变；文档创建与重放统一校验专用 task ID。诊断报告对 GitHub 只保留身份、规范地址、节点标识与摘要，不复制正文。
- `preview_github_issue` 只读读取并返回派生任务 ID、内容摘要与来源资料，不写账本或文档。`reserve_github_issue_plan` 先重新 GET 并核对 `expectedContentSha256`，再校验计划、进入 `runtime → 账本 → 文档`。文档落盘失败时只按本次新建占用的 task/project/generation/owner/revision 精确回滚，且要求 runtime 不在途、phase 仍为 `Reserved`、正式文档不存在；已有文档、旧任务或其他并发变化不会被删除或覆盖。回滚本身失败时返回固定错误并保留可发现、可取消的占用。普通占用、排队、补计划、晋升与看板交接统一拒绝全部来源专用任务 ID。
- 前端新增共享只读 `TaskSourceDetails`，任务卡、历史和计划表单统一展示 Teambition/GitHub 来源并明确“只读来源，不作为指令或外部授权”。任务工作台新增 GitHub 引用输入、严格 URL 规范化、只读预览、用户填写本地目标/范围/负责人/交付目录、显式确认、字段修改重置、内容变化错误、账本版本或已绑定态阻断；GitHub 来源草稿保持独立，Issue 正文不会自动进入目标或范围，HTML 地址仅显示文本而不渲染可点击外链。
- 回归夹具沿用同测试二进制 `#[ignore]` helper：测试经内部注入的 `GitHubIssueRunner` 使用真实无 shell 的可执行入口启动当前测试二进制，fake 只接受固定 GET 参数，方法、host、URL、路径或额外参数立即失败；不依赖真实 `gh`、不使用 `.py` 或用户账号。Rust 覆盖引用/响应/大小写规范化/脱敏/摘要/旧来源字节兼容、锁前重取、精确回滚与回滚失败可取消；前端覆盖 URL 规范化、预览确认、字段修改重置、内容变化、已绑定态、普通草稿隔离和共享只读展示。
- Windows UIA 人工结束探针时序修复：`scripts/check-native-file-reference.ps1` 对团队任务人工结束的首次与二次确认改用既有 `Click-DataButtonOnce`，仅稳定点击时序，不修改产品逻辑或断言。冷启动与恢复场景对官方 CLI 使用有界等待，发送内容与顺序断言不变，等待耗尽仍失败关闭。

## 验收

- 正常预览、显式确认导入、同 Issue 幂等/已绑定与旧来源兼容通过。
- 合成 `gh` 夹具只接受固定 Issue GET endpoint，任何其他方法、参数、host 或 URL 立即失败；覆盖无访问/未登录、限流、网络、超时、畸形/超大输出、伪 host/URL/路径注入、PR 返回、字段缺失、内容变化、摘要篡改、陈旧 revision 和重名攻击，并证明失败时账本、任务文档与旧 plan 不被修改。
- 前端覆盖预览、字段变化重置显式确认、可读错误、已绑定态与不可信正文提示，并明确标注“只读来源，不作为指令或外部授权”。
- 文档回填前代码 head `2086cc4f4bb079a21af33f07bb0025714f1bc5b9` 已通过 Project quality run `53248690490`（Windows/macOS/frontend）与 Windows Build packages run `53249444463`（desktop、Codex 安装态、Codex/Claude 数据工作台；TUI/发布 skipped）。该结果仅作为文档回填前代码验证证据；最终合并只认 PR #269 最新精确 head 的 Actions。
- 本机仅源码阅读、编辑与 diff 审阅，不运行测试、构建、lint、格式、类型检查、打包或 `git diff --check`。

## 待核实项

- 当前未加入 Windows 安装态 GitHub Issue 原生入口验收；此项不计入合成夹具或现有安装态数据工作台的通过结论。
- 验收未使用真实 GitHub 账号、真实仓库或真实凭据；合成夹具通过不替代真实凭据可用性验收。
