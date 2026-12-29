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

## Packaging

以下是构建方法与历史参数示例，不是本轮执行记录；示例版本和输入文件必须按目标候选核对，不可直接作为最新发布指令。

The package workflow builds the desktop and TUI artifacts independently after a
quality-gated commit. The Windows desktop job also runs:

```bash
node scripts/package-npm.mjs \
  target/release/agentterm.exe target/release/agenttermd.exe dist-npm
```

This stages both the real desktop executable and its sibling daemon under
`vendor/` and creates a Windows x64 npm tarball. To publish an authorized release
candidate to npm, configure npm trusted publishing for owner `SophiaData`,
repository `AgentTerm` and workflow `packages.yml`. Run `Build packages` on
`main` with `platform=windows` and `publish_npm=true` after the main quality
gate succeeds. The workflow publishes the verified npm artifact to `next`
with provenance after the Windows desktop and data workbench jobs succeed.
After downloading the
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

## 移动审批和远程运行

启用移动审批前，设置监听地址 `AGENTTERM_MOBILE_BIND`、与证书名称一致的 HTTPS 地址 `AGENTTERM_MOBILE_ENDPOINT`，以及证书链和私钥路径 `AGENTTERM_MOBILE_CERT`、`AGENTTERM_MOBILE_KEY`。开发构建可通过 `AGENTTERM_MOBILE_ASSETS` 指定同版本前端资源。桌面生成短时审批链接，移动设备需信任证书且可达监听地址。

远程运行使用独立的 `AGENTTERM_REMOTE_BIND`、`AGENTTERM_REMOTE_CERT` 和 `AGENTTERM_REMOTE_KEY`。控制端通过 `AGENTTERM_REMOTE_CA` 配置受信任的根证书，登记 Host 时使用证书主机名。

在运行机将任务排入队列，创建配对，核对队首的 Worktree、SHA、CLI 与预算，再授权一次启动。控制端读取运行 ID 后启动。连接中断时查询同一运行 ID。撤销和 daemon 重启使配对失效，已准入的运行继续在运行机核实和审批。

## Project initialization and template upgrades

The template is versioned in `TEMPLATE_VERSION`. Run
`python scripts/configure_project.py --name <project> --stack auto` for a
read-only proposal, then `--apply` once the proposed metadata is correct.
Document stack-specific quality commands and dependency setup before editing
business code. Existing projects upgrade via a reviewed diff, not blind overwrite;
see [template-upgrades.md](template-upgrades.md).
