## Motivation

This change replaces the sparse intake table with a Multica-referenced task workspace. The
task experience now has an application rail, work navigation, project and status views, a
compact task board, and a right-side task preview.

## Changes

The existing Teambition state, approvals, issue lookup, scan action, local-task handoff and
single-slot ledger remain the source of behavior. The app shell hides the session sidebar only
while the intake workspace is open.

## Testing

| Command                                                                                                          | Result (PASS / FAIL / NOT RUN) | Evidence                                                                                                                       |
| ---------------------------------------------------------------------------------------------------------------- | ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------ |
| `pnpm check`                                                                                                     | PASS                           | acbab6b local full gate, 14/14 checks, 28 frontend files / 270 tests, 270 Rust tests with 17 ignored, and 18 TUI tests. Last completed all-platform CI gate is 46507645875; the latest observed completed docs-only workflow 46517517105 had Ubuntu, Windows, and macOS passed; later changes are documentation-only |
| `pnpm exec vitest run src/TeambitionDelivery.test.tsx src/App.dom.test.tsx --maxWorkers=1 --no-file-parallelism` | PASS                           | Focused DOM/workbench regression suite                                                                                         |
| Windows package workflow `46487776388`                                                                           | PASS                           | Windows package for `acbab6b`, NSIS and npm artifacts downloaded and archive hashes matched                                    |
| Windows native UI                                                                                                | PASS                           | Installed at `E:/AgentTerm/app-acbab6b`, real #88 read back, wide and narrow screenshots captured                              |

## AI Usage

Lead self-review inspected the actual diff, ran the focused and full local checks, and compared
the live Multica page structure and side preview with the AgentTerm implementation. No
development or review subagent was used.

## Risks / release boundary

The earlier `8718c65` macOS job was cancelled before steps started because of runner capacity.
The last completed all-platform quality run `46507645875` covered the product-equivalent source. The latest observed completed docs-only workflow 46517517105 had Ubuntu, Windows, and macOS passed; later changes are documentation-only. The Windows package is a
test build. The existing `39d2fbf` installation remains available as a rollback directory.
