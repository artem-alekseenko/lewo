# Implementation Plan: Agent Development Control Plane

**Branch**: `main` | **Date**: 2026-08-10 | **Spec**: [spec.md](spec.md)
**ADR**: [adrs/0001-local-first-development-control-plane.md](adrs/0001-local-first-development-control-plane.md)
**Research**: [research.md](research.md)
**Depends on**: `002-agent-orchestration` (TA001–TA013 accepted; TA014 designed)

## Summary

Design a local-first **Development Campaign Plane** that advances a trusted task
plan by invoking the existing Task Execution Plane. No runtime ships in this
architecture pass.

## System context

```mermaid
flowchart TD
  CLI[Local operator CLI] --> DRW[DevelopmentRunWorkflow]
  DRW --> Plan[TrustedPlanSnapshot Git-bound]
  Plan --> Def[Exact definition digest proof]
  Def --> RTW[RunTaskWorkflow 002]
  RTW --> RFC[ReadyForCommitResult]
  RFC -->|TA016 closes| Term[Typed campaign terminal]
  RFC -->|TA017| CTW[CommitTaskWorkflow 002]
  CTW --> Done[TrustedTaskCompletion]
  Done --> DRW
```

## State machine (conceptual)

### TA016

```text
CAMPAIGN_STARTED
  → PLAN_BOUND (TrustedPlanSnapshot)
  → SELECT_ELIGIBLE_TASK
  → PROVE_DEFINITION_DIGEST
  → TASK_RUNNING (RunTaskWorkflow)
  → TERMINAL: ReadyForCommit | blocked | failed | cancelled | …
  → DevelopmentRunWorkflow CLOSES with typed campaign result
     (ReadyForExplicitCommitResult when ReadyForCommit)
```

No `awaiting_manual_commit` durable state. No observation of independently
launched CommitTaskWorkflow.

TA016 does not commit. TA016 does not advance to the next task. TA016 does not
wait for manual commit.

### TA017 (extends)

```text
… → ReadyForCommit
  → COMMIT_RUNNING (supervisor starts/awaits CommitTaskWorkflow)
  → TASK_COMPLETED (canonical TrustedTaskCompletion)
  → SELECT_ELIGIBLE_TASK | CAMPAIGN_COMPLETE
  → PAUSED / BLOCKED / FAILED (fail closed)
```

## Roadmap

### TA014 — Auditable Authorized Rerun (still in `002`)

Unchanged. Closes deferred `authorizeRerun`. See
`specs/002-agent-orchestration/spec.md`.

### TA015 — Task Plan Authority

**Purpose:** Trusted bind + exact definition authority. No supervisor.

**Status:** accepted.
**Module:** `agent-orchestration/src/plan/`
**Coverage:** `agent-orchestration/test/TA015-coverage.md`

**Must prove:**

1. trusted bind from exact Git plan source (`sourceRepositoryKey`,
   `planSourceRevision`, `sourcePlanLocator`);
2. canonical task definition digests in compact `TrustedPlanSnapshot`;
3. exact task definition used for execution can be resolved from the bound
   revision and digest-verified;
4. current mutable `tasks.md` is not live authority after bind;
5. task selection outside the snapshot fails closed;
6. fail closed before Workflow start if compact manifest cannot safely satisfy
   Temporal payload/history limits.

**Depends on:** TA014 preferred for stable execution-plane reuse.

**Implemented surface (no Workflow):**

- `bindTrustedPlan` / `bindTrustedPlanWithRegistry`
- `assertTrustedPlanSnapshotIntegrity`
- `resolveTrustedTaskDefinition`
- `selectEligibleTask` (pure)
- Speckit parse + `task-definition/speckit-v1` + `task-plan/v1` digests
- read-only Git blob seam `readPlanBlobAtRevision` (fatal UTF-8)

### TA016 — Development Run Supervisor

**Purpose:** One local sequential campaign through `RunTaskWorkflow` only.

**Status:** TA016 accepted.
**Module:** `agent-orchestration/src/workflows/development-run.ts` (+ plan Activity,
  campaign client/CLI)
**Coverage:** `agent-orchestration/test/TA016-coverage.md`

**Must prove:**

1. one local sequential campaign;
2. deterministic eligible-task selection from bound snapshot;
3. exact task authority (digest-proven definition) passed toward `RunTaskWorkflow`;
4. typed terminal inspection;
5. ReadyForCommit produces a typed campaign result and **Workflow closes**.

**Must not:** automatic commit; manual-commit observation protocol; next-task
advancement after ReadyForCommit.

**Depends on:** TA015.

### TA017 — Automatic Commit + Next Task

**Adds:**

1. supervisor starts/awaits exact `CommitTaskWorkflow` inside an irreversible
   non-cancellable settlement scope (once ReadyForCommit is accepted, parent
   cancellation cannot abandon that CommitTask);
2. successful commit produces canonical `TrustedTaskCompletion`;
3. only that completion makes dependencies/next task eligible;
4. Continue-As-New at safe between-task boundaries (compact checkpoint only);
5. full local autonomous loop;
6. cancel-after-successful-settlement → `cancelled` / `kind: after_commit`
   (retains completion; never CAN / never next task).

**Status:** accepted.
**Module:** `agent-orchestration/src/workflows/development-run.ts` (+ completion /
  checkpoint / provenance / invocation pure modules, decoders)
**Coverage:** `agent-orchestration/test/TA017-coverage.md`
**Patch:** `ta017-autonomous-loop-v1` (TA016 Ready histories remain unpatched)
**Replay:** `development-run-ta017-can-source` + `…-can-continuation` (both sides
  of Continue-As-New); TA016 Ready fixture retained

**Depends on:** TA016.

### TA018 — Optional Remote Publication

Optional push/PR with separate credentials. Not required for local autonomy.

**Status:** TA018 accepted.

**Local-first statement:** Local DevelopmentRun completion is authoritative.
Remote publication is an optional post-completion capability.

**Boundary:**

```text
DevelopmentRunWorkflow → completed → LOCAL AUTONOMY COMPLETE

explicit operator action:
development:publish → trusted Client
  (prove describe().type == DevelopmentRunWorkflow,
   describe().taskQueue == agent-orchestration,
   exact closed runId bind, outcome === completed,
   canonical source Workflow ID)
  → RemotePublicationWorkflow
  → agent-publisher Activities → remote Git push → optional GitHub PR
```

Publication MUST NOT be added to `DevelopmentRunWorkflow`, Continue-As-New, or
`DevelopmentRunCheckpoint`. Ordinary campaigns complete without publisher Worker,
network, or publication credentials. Trusted Client MUST NOT accept a source
merely from Workflow ID spelling + result shape.

**Module:** `agent-orchestration/src/publication/` + `src/workflows/remote-publication.ts`
**Worker:** `worker:publisher` / task queue `agent-publisher` (Activity-only)
**CLI:** `development:publish -- --source-workflow-id <DevelopmentRunWorkflowId>`
**Authority:** `RemotePublicationExecutionAuthorityV1` (no secrets)
**Coverage:** `agent-orchestration/test/TA018-coverage.md`
**Replay:** `remote-publication-ta018-happy.history.json`

**Depends on:** TA017. Optional.

## Persistence policy

Prefer, in order:

1. Temporal Workflow state/history for durable campaign orchestration
2. Immutable Git at `planSourceRevision` for canonical task definition bytes
3. Existing `002` capability-root / artifact / local-idempotency mechanisms when
   other durable local bytes are required
4. Another persistence technology only after a separate justified ADR

Do **not** add SQLite/PostgreSQL/MySQL, a completion repository, a plan registry,
or a task-definition ArtifactStore for v1 when Git source is sufficient.

## Continue-As-New

Only between trusted-completed tasks with no open child execution. Carry compact
`DevelopmentRunCheckpoint` only (manifest digests/keys/edges + completion proofs).
Do not carry full task bodies or full commit reports.

v1 policy: **one trusted-completed task per DevelopmentRun Workflow Run**; if
tasks remain after a successful completion, Continue-As-New immediately.

## Open implementation details

Deferred: Search Attributes; production publisher VPS/Ansible deployment
(TA018 runtime is local-first; optional remote publication is implemented).

Resolved in TA015: trusted Git seam is argv-based `git cat-file` on
`<planSourceRevision>:<sourcePlanLocator>` via `agent-orchestration/src/plan/`.

Resolved in TA016: campaign Workflow ID
`lewo:development:v1:<repositoryKey>:<planDigestHex>`; CLI
`development:start|query|result`; typed result
`ReadyForExplicitCommitResult` (`outcome: ready_for_explicit_commit`).

Resolved in TA017: supervisor-owned `CommitTaskWorkflow`; irreversible commit
settlement boundary; canonical `TrustedTaskCompletion`; Continue-As-New
checkpoint with `executionBaseRevision` + policy versions; patch
`ta017-autonomous-loop-v1`; cancelled-after-commit terminal; CAN source +
continuation replay fixtures; campaign continuation/result capacity proven
at initial start before the first execution side effect (capacity cannot
first fail after an irreversible commit).
