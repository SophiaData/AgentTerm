## Motivation

This change replaces the sparse intake table with a Multica-referenced task workspace. The
task experience now has an application rail, work navigation, project and status views, a
compact task board, and a right-side task preview.

## Changes

The existing Teambition state, approvals, issue lookup, scan action, local-task handoff and
single-slot ledger remain the source of behavior. The app shell hides the session sidebar only
while the intake workspace is open.

## Testing

| Command | Result (PASS / FAIL / NOT RUN) | Evidence |
| --- | --- | --- |
| `pnpm check` | PASS | Local full project quality gate, 14/14 checks |
| `pnpm exec vitest run src/TeambitionDelivery.test.tsx src/App.dom.test.tsx --maxWorkers=1 --no-file-parallelism` | PASS | 24 focused DOM/workbench tests |
| Windows package workflow `46469530493` | PASS | Windows package for `8718c65`, NSIS and npm artifacts downloaded and archive hashes matched |
| Windows native UI | NOT RUN on this commit | A prior live app remains open with a resumable Claude session and must be closed through the normal app flow before replacement |

## AI Usage

Lead self-review inspected the actual diff, ran the focused and full local checks, and compared
the live Multica page structure and side preview with the AgentTerm implementation. No
development or review subagent was used.

## Risks / release boundary

The macOS quality job for the earlier `8718c65` run was cancelled before steps started and
remained queued on rerun. Ubuntu and Windows quality checks passed. The Windows package for
the later `8810144` commit is still pending. The existing `39d2fbf` installation remains the
rollback target until the new package is installed and its data hashes are rechecked.
