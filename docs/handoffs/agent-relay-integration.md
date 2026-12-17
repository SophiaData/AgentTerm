# Agent relay integration handoff

- Owner: lead
- Branch: `feat/agent-relay`
- Scope: integrate the controlled agent team relay commit `ab77624` with the latest `origin/main`; preserve the relay implementation and the main branch ACP/documentation changes.
- Files: relay implementation/tests, current product records, and merge-resolution changes only.
- Current state: merge conflicts in `CHANGELOG.md`, `docs/tasks.md`, and `docs/testing.md` were resolved by retaining both sides; the relay ledger blocker remains the current product next item.
- Validation: with `CI=true`, `python scripts/verify_project.py` and `python scripts/run_quality.py` passed after merge resolution; frontend 274 tests, Rust 286 passed / 4 ignored, and TUI 18 passed.
- Delivery: push `feat/agent-relay`, open a PR to `main`, and merge only after required checks and explicit user authorization.
