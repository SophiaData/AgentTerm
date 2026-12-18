# SophiaData Project Agent Rules

Applies to GPT, Claude Code, Codex, DSH and other coding assistants working on this repository.

- Confirm the repository root and applicable rules when taking over. Use [PROJECT_INDEX.md](PROJECT_INDEX.md) only when routing is needed; select relevant sections rather than loading every linked document.
- Follow the authorized scope and acceptance criteria; inspect relevant source and tests when changing application behavior. Documentation-only work does not require reading unrelated implementation or historical test logs.
- Current user direction (2026-12-04): each session handles one task serially; user-authorized sessions may develop independent tasks concurrently in separate worktrees and branches. Integration stays serial. This supersedes the project-wide single-development-task rule; it does not change product runtime concurrency. Do not automatically spawn subagents or additional sessions. Label lead self-review accurately; follow `docs/workflow.md`.
- Product runtime constraints belong in [architecture](docs/architecture.md); current product progress belongs in [tasks](docs/tasks.md). Development-session concurrency does not change product runtime concurrency.
- Prefer existing components and public interfaces. Keep changes scoped; avoid speculative refactors.
- Do not record credentials, tokens, cookies, or local environment secrets in code, logs or PRs.
- Before editing, inspect the current branch, status and worktree list. Use one dedicated worktree and topic branch per task/session, record ownership and edit scope in `docs/handoffs/<task>.md`, and resolve overlapping ownership before editing. Never switch, stage, stash or commit in another session's checkout. Preserve unrelated changes.
- When the current task permits Git writes, checkpoint meaningful progress following [workflow section 6](docs/workflow.md#6-会话与成本纪律). Explicit read-only, no-commit or no-push instructions override checkpoint defaults; document unsaved/unsynced status only when documentation writes are allowed. Operational instructions are not authorization.
- Add regression tests for behavior changes. Never invent results or downgrade a check to pass.
- Review actual diffs and test evidence. Under the current no-subagent direction, perform and record lead self-review; do not fabricate independent approval. Product runtime reviewer roles remain a separate planned capability.
- Do not auto-merge, deploy, release, publish, or modify production without explicit authorization.
- For DataWorks and similar production systems, modify drafts only when authorized; never submit/publish production nodes automatically.
- CI is the executable quality gate; instructions and Skills alone do not enforce behavior.
- Project discipline (2026-12-18): run automated tests, builds, and full quality checks only in GitHub Actions. Do not run local test, build, or check commands; local work is limited to source inspection, edits, diff review, and documentation checks unless the user explicitly authorizes a specific local diagnostic command. Do not treat an earlier CI pass as evidence for a newer commit.
- Use `.agents/skills/` instructions for planning, implementation, review and PR preparation.

## AgentTerm stack rules

- Keep the renderer sandboxed: no Node.js integration and no arbitrary shell execution from the frontend.
- Validate tool IDs and project directories in Rust before starting a PTY; removing a project must never remove user files.
- Application delivery/merge requires the candidate's configured quality gate, preferably through GitHub Actions; checkpoint commits/pushes do not wait for the full gate. For a task limited to documentation/navigation, inspect only its changes and directly related links; do not start builds, services or CI beyond the user's scope. Verification requirements do not authorize installation, commits, pushes or releases.
- Build only macOS arm64 and Windows x64 packages. Package generation is separate from an authorized formal release.
- Update records only for permitted tasks with substantive changes; read-only tasks do not write logs or handoffs. Each fact has one authoritative home, routed by [PROJECT_INDEX.md](PROJECT_INDEX.md); other documents use a short summary and link. The integration owner consolidates authorized task updates serially.

## 上下文读取

- 按当前问题选择资料，不因文件存在、可能有用或被索引链接就读取。索引是条件路由，不是必读清单。
- 优先使用已加载且仍有效的信息，不重复读取。需要查找时，依次按索引或限定范围搜索、定位标题/符号/关键词、读取命中片段及必要上下文。
- 不默认读取全部项目文件，也不默认全文读取选中的文件；定位文件后继续定位相关章节、条目、函数或配置项。
- 只有证据不足、存在冲突或需要核对直接依赖时才扩大范围；信息足够即停止。不得连续分段读取，变相遍历无关全文。
- 全文读取仅用于短小且全部相关的文件、完整理解适用规则，或明确需要整份审查的任务；不得扩展为全目录或全项目读取。
- 不为节省上下文跳过适用规则，也不因片段过窄而断章取义。需要判断条款时保留前提、例外和适用范围。
- 历史、日志、依赖、产物和数据目录不默认读取；追溯时先限定主题、日期或对象搜索。不读取密钥及无关私人数据。

## 文档写入与证据

- 仅在任务允许且信息有实质变化时更新；只读任务不改记录。已有等价文件/章节优先沿用，不重复建档、不强制改名；没有独立用途时不新建 `PROJECT_NOTES.md`。
- 每类事实只设一个权威来源，其他位置使用简短摘要和相对链接；职责见 [项目索引](PROJECT_INDEX.md)。索引与入口不复制专题正文。
- 修改前读取目标部分及必要上下文，局部修改使用定点编辑；不得根据局部阅读覆盖整份文件。保留用户修改和既有成果，无法确认覆盖边界时先澄清。
- 当前状态直接修订；有价值的旧过程在确有必要时归档并链接，不反复追加矛盾快照，不保存完整聊天和操作流水账。日志只留可追溯的结果摘要。
- 区分事实、计划、建议、已确认决定与待核实事项；区分代码完成、测试通过、安装验证、用户验收和发布授权。没有证据的事实标注待核实，不编造项目情况。
- 命令已配置不等于执行成功，历史结果不等于当前证据，文档中的操作步骤不构成执行授权。记录检查时注明对象/提交、日期、环境或范围及未验证项。
- 使用清晰标题和项目内相对链接，不写入秘密、完整私人数据或个人设备私有路径；本机路径仅在确有必要且已授权时现场查询，不固化为跨机器事实。
- 文档任务完成后只检查本次改动及直接关联的链接，核对职责、读写规则、权威来源与保留内容；报告新建、修改、沿用、检查结果和待核实项后结束，不自动扩展为全项目审计。

## V2 policy

Before shipping application code, run `python scripts/configure_project.py`
with the real project name/stack, configure non-placeholder tests in the
`quality_checks` array, and run the template contract tests. Template version
is tracked in `TEMPLATE_VERSION`; updates require a reviewed PR following
[upgrade guidance](docs/template-upgrades.md). The declared command categories
are an audit signal, not evidence that an arbitrary test command is meaningful.
