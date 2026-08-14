# ADR 0001: Local-First Development Control Plane

- **Status**: TA015–TA019 accepted
- **Date**: 2026-08-10
- **Decision owners**: Developer-platform architecture
- **Related**: `002` ADR-0001; FR-DCP-001–017; post-TA013 baseline + correction pass;
  TA015 accepted in `agent-orchestration/src/plan/`; TA016 DevelopmentRunWorkflow
  accepted

## Context

LEWO agent orchestration is a single-user developer tool. TA001–TA013 delivered a
Task Execution Plane with strong isolation, explicit local commit, and optional
VPS production containment. The post-TA013 design correctly split `002` / `003`
and chose local-first operation, but left three blocking gaps:

1. `definitionDigest` without an explicit resolve+prove path from immutable plan
   source into execution;
2. completion fields that risked treating Temporal Run ID / timestamps as
   domain authority;
3. a TA016 `awaiting_manual_commit` state that implied an undefined external
   commit observation protocol.

## Decision

1. **Split capabilities:** `002` = Task Execution Plane; `003` = Development
   Campaign Plane.
2. **Local-first primary topology;** optional VPS/Ansible remains secondary.
3. **Close `002` with TA014** (`authorizeRerun`) before treating the execution
   plane as stable reusable infrastructure.
4. **Git-bound plan authority:** repository-backed v1 campaigns require
   `sourceRepositoryKey`, `planSourceRevision`, `sourcePlanLocator`, compact
   task manifest (`taskKey`, `definitionDigest`, `dependsOn`, `ordinal`), and
   `planDigest`. No authoritative `planId` / plan registry.
5. **Exact definition proof before execution:** resolve canonical definition
   from the bound Git revision and prove digest equality; fail closed otherwise.
   Distinguish `planSourceRevision` from `executionBaseRevision`.
6. **Canonical TrustedTaskCompletion** is commit-bound and uses source-first
   RunTask identity; omit `commitRunId` and `completedAtUtc` from authority.
7. **TA016 closes** on typed ReadyForCommit (or non-success) without remaining
   open for manual commit sync. **TA017** owns CommitTaskWorkflow + next task;
   commit settlement is an irreversible non-cancellable supervisor boundary
   (cancellation cannot abandon an in-flight CommitTask; success under cancel
   yields cancelled-after-commit with TrustedTaskCompletion retained).
8. **Persist** campaign state in Temporal (+ Git for definition bytes). **No**
   new control-plane database / ArtifactStore for plan text in v1.
9. **Compact Event History:** digests/keys/edges/completions only; Continue-As-New
   carries compact checkpoint only. TA017 replay covers both CAN source and
   continuation histories. Campaign continuation/result capacity is proven at
   initial start before the first execution side effect — capacity cannot first
   fail after an irreversible commit.
10. **TA019 legacy baseline + resumable campaign:** adopt pre-control-plane work
    via human-reviewed `development-completion-baseline/1` bound at the same
    exact `planSourceRevision` (never Markdown checkboxes; never fabricated
    `TrustedTaskCompletion`). Operator pause/resume at safe boundaries;
    retry-safe blocked/failed enter durable PAUSED; security/invariant failures
    remain terminal. Checkpoint v2 carries compact baseline authority.

## Consequences

- Mutable working-tree `tasks.md` cannot silently become execution authority.
- Long-running campaigns may advance `executionBaseRevision` while definitions
  remain frozen at `planSourceRevision`.
- Autonomous loop is an accepted TA017 milestone. TA018 optional remote
  publication is implemented as a separate post-completion Workflow/Worker;
  local DevelopmentRun completion remains authoritative.
- Temporary manual-commit synchronization complexity is not built.
- Existing product campaigns start via `development:adopt` with
  `tasks.generated.md` + reviewed `development-baseline.json` (T001–T096), not
  by inventing historical CommitTask proofs.

## Risks

| Risk | Mitigation |
|------|------------|
| Campaign Workflow history growth | Compact manifest; Continue-As-New between completed tasks only; derived payload ceilings + initial capacity preflight |
| Post-commit checkpoint incapacity | Prove capacity before first RunTask; CAN size assert remains fail-closed invariant |
| Mutable tasks.md confusion | Git bind + digest proof; checkbox non-authority |
| Premature auto-commit | TA016 closes at ReadyForCommit; TA017 adds commit |
| Cancel abandons in-flight commit | Non-cancellable settlement; cancelled-after-commit retains completion |
| Definition drift mid-campaign | Fail closed; future explicit rebind (undesigned) |
| Run ID as fake completion | Canonical fields exclude current Run ID / commitRunId / time |
| Platform overgrowth | Explicit non-goals; no plan registry / DB |
| Weakened isolation “because single user” | ADR forbids; reuse `002` Workers/trust matrix |
