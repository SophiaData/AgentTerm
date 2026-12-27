# Development workflow

Context selection and documentation writes follow [AGENTS.md](../AGENTS.md).
Use the [project index](../PROJECT_INDEX.md) only when routing is needed. These
procedures do not authorize commands or override the user's current task scope.

1. **Plan**: inspect the repository and task; document scope, non-goals, risks and acceptance criteria.
2. **Implement**: assign one task/session to one worktree and branch, record scope/ownership in `docs/handoffs/<task>.md`, and change the smallest possible surface; add tests and docs. Independent user-authorized sessions may work concurrently; integration is serial.
3. **Verify**: run relevant, authorized checks configured in `project-policy.json`; report actual results. Documentation-only tasks inspect only their changes and direct links, without automatically building, installing dependencies or running services.
4. **Review**: each session checks actual diffs, security, compatibility and evidence serially and labels lead self-review accurately. Parallel sessions do not authorize automatic subagent/session spawning. Product runtime reviewer roles are a separate capability.
5. **Deliver**: use the PR template; wait for CI and authorized human review before merge.

Do not automatically publish, release, deploy or alter production services. An AI `PASS` is not an authorized merge.

When continuing work, locate the relevant integration priority in [tasks](tasks.md)
and your task's handoff. Update evidence only when writes are permitted and facts
change; read-only tasks do not update records. The integration owner serially
consolidates shared task/testing/changelog/monthly-log updates from task branches.
Update PRD/architecture/workflow when their respective decisions change. Existing
acceptance criteria remain frozen unless a change is explicitly called out.
Documentation-only work must preserve the commit and environment of historical
runtime evidence instead of claiming those checks ran on a new application build.

When Git writes are permitted, checkpoint after meaningful steps, before long checks or handoff, and at the next
safe opportunity when edits accumulate for about 30 minutes. Inspect the branch
and staged diff, commit explicit task-owned paths, push to the task branch, and
verify the remote SHA. Unfinished or failing work may be saved as `wip: ...` with
truthful gaps in the handoff; delivery/merge still requires the full quality gate.
Never force-push or push directly to the default branch. A failed push leaves a
local-only checkpoint and must be reported. Full checks run preferably in GitHub
Actions; the current workflow requires a PR (a draft is sufficient) for task
branches. See [workflow](workflow.md) sections 1 and 6 for shared resources,
ownership conflicts, interruption recovery and adoption of rule changes.

## 操作前提与验证

本节承担 RUNBOOK 职责。2026-12-04 仅核对已有文档和命令配置入口，下面的开发、构建和安装命令本轮均未执行；配置存在不代表成功。执行某项操作前只读该行及其直接前置，先确认授权、平台和共享资源归属。

| 操作       | 前置条件与入口                                                                                                                 | 验证方式                                                                   |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- |
| 本地开发   | 按 [README](../README.md#本地开发) 确认工具链；只有获准安装/运行时才执行安装及 `pnpm dev:app`                                  | 实际应用启动与对应操作结果；不能用启动命令存在替代冒烟                     |
| 应用质量门 | 已准备工具链，任务允许执行；命令和检查类别以 [project-policy.json](../project-policy.json) 为准；`pnpm check`，完整检查优先 CI | 核对目标提交、每项退出结果和未验证项；相关证据按对象写入 testing           |
| 纯文档校验 | 仅本次修改和直接链接；不需要安装依赖或运行服务                                                                                 | 检查 diff、职责与规则一致性、链接存在及必要锚点；不声称应用测试通过        |
| 安装包生成 | 按下方 Packaging 及 [packages workflow](../.github/workflows/packages.yml) 确认输入、目标和授权                                | 核对对应提交、工作流结果与产物；构建成功不代表安装验证、用户验收或发布授权 |
| 中断恢复   | 按 [workflow 第 6 节](workflow.md#6-会话与成本纪律) 核对本任务 handoff、工作区和共享资源归属                                   | 明确当前改动、检查结果与下一步；远端未回读则不声称已同步                   |

Automated tests, builds and full quality checks run only in GitHub Actions
(project discipline, 2026-12-18). Do not run local test, build or check
commands unless the user explicitly authorizes a specific local diagnostic;
local work is limited to source inspection, edits, diff review and
documentation checks. `pnpm test` uses Vitest's default isolated file
parallelism. Rust tests run with the default test-harness parallelism; tests
that mutate process environment variables hold a module-local mutex so they
cannot overlap another environment mutation in the same test binary.

GitHub Actions runs pure frontend and contract checks on Ubuntu, Rust workspace
checks on Windows, and Rust checks on macOS only when a pull request changes
Cargo or Rust source paths. `push` to `main` and `workflow_dispatch` always run
all groups. Both Cargo jobs cache the root workspace `. -> target` through
`Swatinem/rust-cache`; `setup-node` caches pnpm dependencies. Concurrency
regression fixtures still exercise competing processes inside one test; they
are not separate development agents or parallel test workers.

For a new stack, configure real test/typecheck/lint commands in `project-policy.json` before shipping source.

## 移动 HTTPS 开发验收

使用已构建的前端目录和已签发、受目标浏览器信任的 TLS 证书。显式启动 daemon 或桌面前，在其进程环境中设置以下变量。

- `AGENTTERM_MOBILE_BIND` 为用户指定的监听 IP 和端口。
- `AGENTTERM_MOBILE_ENDPOINT` 为与监听端口一致的 HTTPS origin，证书须覆盖其主机名。
- `AGENTTERM_MOBILE_CERT` 和 `AGENTTERM_MOBILE_KEY` 为 PEM 证书链与对应私钥文件路径。
- `AGENTTERM_MOBILE_ASSETS` 可指定对应候选的前端构建目录。完整安装包自带同版本资源，默认直接使用包内目录。

桌面远程配对面板创建的限权链接指向配置后的 HTTPS 审批页，手机需具备到该地址的网络可达性与有效证书信任。移除监听配置后重新启动仅提供本机控制面。测试及构建均通过 GitHub Actions，`scripts/check-mobile-https.py` 会在临时本机环境生成测试证书、启动真实 daemon、验证 TLS/页面资源/审批回执/撤销与正常退出，无需业务账号。

## 加密远程 runtime

远程 runtime 默认关闭。显式配置 `AGENTTERM_REMOTE_BIND`、`AGENTTERM_REMOTE_CERT` 和 `AGENTTERM_REMOTE_KEY` 后，daemon 额外监听独立 HTTPS 控制面。桌面通过本机控制面显式创建 15 分钟远程 runtime 配对，服务端只保存配对摘要，撤销或重启后立即失效。该 listener 与本机 loopback 控制面、移动审批 listener 使用独立连接额度。

控制机登记 LAN/Tailscale Host 时，地址填运行机 IP 和 HTTPS 端口，名称填证书对应的 TLS 主机名。控制机进程通过 `AGENTTERM_REMOTE_CA` 指定信任根。配对失效、证书不匹配或连接中断时拒绝操作。

1. 在运行机工作流页配置任务、CLI、预算与验收命令，选择“加入队列”。在远程开发机面板创建配对并核对队首，检查独立 Worktree、Git 基线和执行参数，明确允许一次启动。
2. 在控制机登记该 Host，核实远程任务，再按运行 ID 启动。请求超时后只核实运行状态。遇到 `UNKNOWN`、`STALE` 或授权过期时，在运行机核对原记录。
3. 在运行机撤销配对或重启后，设备失去查询和启动权限。撤销不会终止已经准入的任务，后续审批与人工交付仍在运行机处理。

## 存量迁移、切换和回滚方案

在任务卡的建模交付包中选择存量迁移。先核对已登记的来源、目标、字段、主键、调度与过滤范围。指定现有节点、候选节点、按左闭右开划分的回填窗口、核对指标、允许偏差和回滚责任人。保存到已存在的项目产物目录，方案引用本任务的六份文件及其完整摘要。变更任一输入、任务代次或产物后重新核对。

1. 盘点旧版脚本、依赖、调度、权限、消费者和最后成功水位，保存带版本的恢复点。按时间窗分批回填候选，旧链路保持供数。遇到失败或超时先核对原实例，记录缺口和已完成区间，禁止盲目重跑。
2. 在同一水位对比两侧主键覆盖、重复、空值、关键指标和抽样明细。独立复核确认阈值、证据与脚本版本一致后，由人逐项核准对象、环境、动作和范围。先冻结旧写入并追平尾差，再切换已登记消费者；核对发布版本、实例和首个完整周期的数据。任一项缺失即暂停。
3. 超阈值、重复写入或水位回退时停止后续批次，先确认当前写入与外部实例已静止。按单独授权恢复旧消费者、原调度、旧版本和原水位，按缺口补齐并重新对账。保留新旧证据与人工结论。结果未知的操作只按原请求编号查证。

任务卡生成的本地方案不授予外部写权限。节点变更、需求登记或回写、知识候选归档分别使用独立的人员授权和幂等回执。生产动作仅可交由已有受控入口执行。

## Packaging

以下是构建方法与历史参数示例，不是本轮执行记录；示例版本和输入文件必须按目标候选核对，不可直接作为最新发布指令。

The package workflow builds the desktop and TUI artifacts independently after a
quality-gated commit. The Windows desktop job also runs:

```bash
node scripts/package-npm.mjs \
  target/release/agentterm.exe target/release/agenttermd.exe dist-npm
```

This stages both the real desktop executable and its sibling daemon under
`vendor/` and creates a Windows x64 npm tarball. Release publication remains
manual. After downloading the
builder artifacts, assemble normalized names and hashes with:

```bash
node scripts/package-release.mjs \
  --installer AgentTerm_0.2.0-rc.14_x64-setup.exe \
  --desktop agentterm.exe \
  --tui agentterm-tui.exe \
  --npm agentterm-0.2.0-rc.14.tgz \
  --output dist-release
```

The script writes `SHA256SUMS.txt` and `release-manifest.json`; creating the
GitHub pre-release remains an explicit authorized action.

## Project initialization and template upgrades

The template is versioned in `TEMPLATE_VERSION`. Run
`python scripts/configure_project.py --name <project> --stack auto` for a
read-only proposal, then `--apply` once the proposed metadata is correct.
Document stack-specific quality commands and dependency setup before editing
business code. Existing projects upgrade via a reviewed diff, not blind overwrite;
see [template-upgrades.md](template-upgrades.md).
