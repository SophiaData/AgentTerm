# Template versions and upgrade policy

The root `TEMPLATE_VERSION` and `project-policy.json.template_version` define the copied
project's baseline. Use them to compare versions; they are **not** automatic updates.

- New projects start with a snapshot of `SophiaData/agent-project-template`.
- Existing projects keep local modifications. Never replace `AGENTS.md`, Skills,
  policy, CI or architecture documents without inspecting the diff.
- Propose upgrades through a dedicated PR. Compare the old and new template
  versions, migrate the `project-policy.json` schema if needed, and rerun checks.
- For V1 → V2: rename `quality_commands: [[...]]` to
  `quality_checks: [{"category": "test", "argv": [...]}]` as appropriate.
  Each application source repository must declare at least one real `test` check.
- Template updates do not merge, deploy, publish or submit DataWorks nodes.
- The global `sophiadata-init-project` Skill reads this repository as the
  **single source**; it must not embed a second copy of these documents.

## Adopted baseline: 2.8.0 (documentation governance)

The repository adopts the template 2.8.0 records-and-evidence rules. The template's
"Records and evidence" owner split maps to this repository's existing documents:

- reference documents: `docs/architecture.md`, `docs/design-system.md`, `docs/development.md`, `docs/workflow.md`, and the test strategy in `docs/testing.md`;
- records: `docs/tasks.md` (task ledger), `docs/handoffs/<task>.md` (handoff), `docs/task-log/YYYY-MM.md` (monthly log), dated verification entries in `docs/testing.md`, and `docs/tech-debt.md`.

The rules themselves are owned by `AGENTS.md` ("文档写入与证据") and `docs/workflow.md`; do not copy them here. This is a documentation-governance alignment only: the template's Agent Notes lifecycle, `scripts/instruction_chain.py`, and its full governance verifier are not adopted. This repository's `scripts/verify_project.py` and contract tests remain its executable gate, and more specific local rules take precedence.
