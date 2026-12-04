# SophiaData Project Agent Rules

Applies to GPT, Claude Code, Codex, DSH and other coding assistants working on this repository.

- Read `docs/architecture.md`, `docs/development.md` and `docs/testing.md` before substantive changes.
- Follow the project plan and acceptance criteria; inspect source and tests before editing.
- Current user direction (2026-12-04): each session handles one task serially; user-authorized sessions may develop independent tasks concurrently in separate worktrees and branches. Integration stays serial. This supersedes the project-wide single-development-task rule; it does not change product runtime concurrency. Do not automatically spawn subagents or additional sessions. Label lead self-review accurately; follow `docs/workflow.md`.
- The target product has an application-wide single-main-task limit across projects and windows. The occupancy ledger, native relay core, task page and artifact references are implemented; managed CLI dispatch, queue, safe recovery and evidence-based completion remain pending. See `docs/tasks.md` and `docs/architecture.md`.
- Prefer existing components and public interfaces. Keep changes scoped; avoid speculative refactors.
- Do not record credentials, tokens, cookies, or local environment secrets in code, logs or PRs.
- Before editing, inspect the current branch, status and worktree list. Use one dedicated worktree and topic branch per task/session, record ownership and edit scope in `docs/handoffs/<task>.md`, and resolve overlapping ownership before editing. Never switch, stage, stash or commit in another session's checkout. Preserve unrelated changes.
- Save progress at meaningful steps and before long checks, handoff or interruption; when edits accumulate for about 30 minutes, checkpoint at the next safe opportunity. Commit only explicit task-owned paths, then push to that task's remote branch and verify the remote SHA. WIP commits may contain unfinished work or failing checks when clearly recorded; they are not delivery approval. No credentials, unrelated files, force-pushes or direct pushes to the default branch. See `docs/workflow.md` section 6 for recovery and push-failure handling.
- Add regression tests for behavior changes. Never invent results or downgrade a check to pass.
- Review actual diffs and test evidence. Under the current no-subagent direction, perform and record lead self-review; do not fabricate independent approval. Product runtime reviewer roles remain a separate planned capability.
- Do not auto-merge, deploy, release, publish, or modify production without explicit authorization.
- For DataWorks and similar production systems, modify drafts only when authorized; never submit/publish production nodes automatically.
- CI is the executable quality gate; instructions and Skills alone do not enforce behavior.
- Use `.agents/skills/` instructions for planning, implementation, review and PR preparation.

## AgentTerm stack rules

- Keep the renderer sandboxed: no Node.js integration and no arbitrary shell execution from the frontend.
- Validate tool IDs and project directories in Rust before starting a PTY; removing a project must never remove user files.
- Require `pnpm check` on the candidate before delivery/merge, preferably through GitHub Actions; checkpoint commits/pushes do not wait for the full gate. It covers frontend and Rust checks as well as the template contract. A branch push alone does not trigger the current quality workflow; use a draft PR to obtain CI evidence.
- Build only macOS arm64 and Windows x64 packages. Package generation is separate from an authorized formal release.
- Keep each task's handoff current, with one explicit next step and truthful check results. The integration owner serially consolidates task status/evidence into `docs/tasks.md`, `docs/testing.md`, `CHANGELOG.md` and monthly logs; task sessions propose these updates in their own branches. Distinguish implementation, simulated tests, native operation, human acceptance, merge and release.

## V2 policy

Before shipping application code, run `python scripts/configure_project.py`
with the real project name/stack, configure non-placeholder tests in the
`quality_checks` array, and run the template contract tests. Template version
is tracked in `TEMPLATE_VERSION`; updates require a reviewed PR following
[upgrade guidance](docs/template-upgrades.md). The declared command categories
are an audit signal, not evidence that an arbitrary test command is meaningful.
