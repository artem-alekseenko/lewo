# Tasks: verification contracts

Feature 007 is an explicitly authorized change to the Temporal orchestrator.
Read specs/007-verification-contracts/spec.md, AGENTS.md and the existing
orchestrator task authority, validation, continuation and replay designs. Do not
reopen old feature tasks, alter historical execution records, or deploy/push.
The feature 006 T003 paused snapshot must remain recoverable. This plan uses a
single phase; keep every result independently reviewed and tested. For all pending
tasks, read simplification.md FIRST: it supersedes conflicting spec/design text.
Do not import the previous unaccepted T002 static-scanner snapshot. No new agent
architecture feature or extra security-analysis project is authorized by this plan.

## Phase 1: Reliable verification authority

- [x] T001 Design the versioned verification contract, trusted catalog authority, all-task preflight, safe amendments and unchanged-review loop detection in specs/007-verification-contracts/design.md. Trace current T003 failure and compatibility with frozen campaigns; identify safety invariants and executable test cases. (depends: none)
- [ ] T002 Fix check selection using the existing task declarations and gate resolver: add fixed ordinary web check identities, automatically select relevant web checks by changed paths, include orchestrator unit tests for orchestrator changes, and validate declared checks across the complete plan before any model starts. Use the frozen Git task definition as the versioned check manifest; no new catalog framework, JS/configuration analyzer or custom sandbox. Keep parameter bounds and no arbitrary shell; add regression tests for the missing web/unit gate cases and unknown mandatory checks. (validation: ao-test-unit) (depends: T001)
- [ ] T003 Reuse existing snapshot-bound validator reports, add honest ordinary zero/unknown-test diagnostics where practical, and prevent correction loops: missing verification becomes a typed actionable pause with continuation, and repeated blocking findings with unchanged code/evidence stop boundedly. Keep old replay compatibility; no hot check authority mutation, authenticated discovery protocol or runner source analysis. Add targeted workflow and evidence regression tests. (validation: ao-test-unit) (depends: T002)
- [ ] T004 Verify end-to-end the feature 006-like web-plus-Cargo evidence flow and bounded missing-check/repetition behavior, run full orchestrator checks and document exact return to the retained feature 006 T003 snapshot in validation.md. Record real commands, trust-model limits, deferred original requirements and closed production gates. Do not deploy or launch another campaign. (validation: ao-check) (depends: T003)

Original pending T005-T008 are superseded by this reduced scope, not completed.
Their original definitions and every prior snapshot remain in Git/Temporal history.
