# Development workflow

1. **Plan**: inspect the repository and task; document scope, non-goals, risks and acceptance criteria.
2. **Implement**: change the smallest possible surface in a feature branch/worktree; use two concurrent `claude -p` workers for disjoint scoped modules with exact interfaces. The lead reviews, integrates and runs tests serially.
3. **Verify**: run relevant checks configured in `project-policy.json`; record exact results.
4. **Review**: independent Claude sessions review the implementation under the [workflow](workflow.md#4-主-agent-自检与-claude-只读审核). Findings return to the corresponding worker, and the lead checks the fixes and runs the tests serially before integration.
5. **Deliver**: use the PR template; wait for CI and authorized human review before merge.

Do not automatically publish, release, deploy or alter production services. An AI `PASS` is not an authorized merge.

Follow the single next task and phase dependencies in [tasks](tasks.md). Update
that ledger and [testing](testing.md) when evidence, blockers or status change;
update PRD/architecture/workflow when their respective decisions change. Existing
acceptance criteria remain frozen unless a change is explicitly called out.
Documentation-only work must preserve the commit and environment of historical
runtime evidence instead of claiming those checks ran on a new application build.

Test execution stays serial. `pnpm test` uses one worker without file
parallelism, and GitHub Actions runs Rust checks with `RUST_TEST_THREADS=1`. Per user direction on
2026-11-24, GitHub Actions allows multi-core compilation, caches Cargo/pnpm
dependencies via `Swatinem/rust-cache` and `setup-node`, and runs independent
Linux/Windows/macOS runner jobs concurrently so feedback and packaging do not
wait serially across VMs. Concurrency regression fixtures still exercise
competing processes inside one test; they are not separate development agents
or parallel test workers.

For a new stack, configure real test/typecheck/lint commands in `project-policy.json` before shipping source.

## Packaging

GitHub Actions runs the complete frontend and Rust build, quality checks and
packaging. Pushing changes outside `docs/` to `feat/teambition-delivery` starts
`Build packages` for Windows x64 and macOS arm64, including their TUI binaries.
The Windows trial opens the executable from the same run's desktop package on
a fresh GitHub runner. It saves a project and a filtered work view, restarts
the app, and checks the project details and applied view against the saved values.
Find the installers, TUI binaries and trial receipt under **Artifacts** in that run.
For an on-demand desktop-only build, select `windows` and clear `include_tui`
when running the workflow manually. Local checks can use targeted frontend tests,
type checking and linting.

The Windows desktop job packages the executable with this command.

```bash
node scripts/package-npm.mjs src-tauri/target/release/agentterm.exe dist-npm
```

This stages the real desktop executable under `vendor/` and creates a Windows
x64 npm tarball. Release publication remains manual. After downloading the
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
