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
- [x] T002 Fix check selection using the existing task declarations and gate resolver: add fixed ordinary web check identities, automatically select relevant web checks by changed paths, include orchestrator unit tests for orchestrator changes, and validate declared checks across the complete plan before any model starts. Use the frozen Git task definition as the versioned check manifest; no new catalog framework, JS/configuration analyzer or custom sandbox. Keep parameter bounds and no arbitrary shell; add regression tests for the missing web/unit gate cases and unknown mandatory checks. (validation: ao-test-unit) (depends: T001)
Original pending T005-T008 are superseded by this reduced scope, not completed.
Their original definitions and every prior snapshot remain in Git/Temporal history.

## Closed after T002 (owner decision 2026-11-16)

Former T003 (loop prevention by fingerprinting reviewer prose) and T004 (end-to-end
evidence verification) are superseded, not completed. Detecting repeated findings
from natural-language text is ill-posed: nine review rounds each found a new edge
case. Loop prevention is replaced by a bounded review budget with a final review
round, preserved work branches on every stop and area-based gate selection,
implemented directly as small orchestrator commits. The unaccepted T003 snapshot
is kept as branch wip/007-t003-unaccepted for history only; do not import it.
