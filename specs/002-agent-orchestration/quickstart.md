# Quickstart: Agent Orchestration

**Feature**: `002-agent-orchestration`
**Status**: TA002 TypeScript workspace bootstrap available; Temporal runtime still planned

This guide describes what is runnable after TA002 and the **planned** local developer
flow for TA003–TA005. Commands marked `planned` must not be treated as currently
runnable entry points.

## Current state (after TA002)

Available now:

- Architecture package under `specs/002-agent-orchestration/`.
- `.agent/` policy package `1.0.0` and `python3 scripts/verify-agent-policies.py`
  (package/examples verification only).
- `agent-orchestration/` TypeScript bootstrap (standalone private npm package).
- Pinned Temporal TypeScript SDK (`@temporalio/*` exact `1.21.1`).
- `npm ci --prefix agent-orchestration` / `npm --prefix agent-orchestration run check`.

Still not available:

- Temporal Compose / local stack — TA003
- Actual Workers / `RunTaskWorkflow` — TA004
- Integration / replay suite — TA005
- Codex integration — TA008

## TA002 bootstrap validation

From the repository root (Node 24 / npm 11; see `agent-orchestration/.nvmrc`):

```bash
npm ci --prefix agent-orchestration
npm --prefix agent-orchestration run check
```

Temporal Server is **not** required for these commands. `check` verifies SDK pins,
typechecks, and builds the bootstrap package only.

## Planned local topology

```text
Temporal Service (samples-server based Compose or start-dev convenience)
Temporal UI (localhost only)
TypeScript Workers (each needs Temporal endpoint; role-specific egress):
  agent-orchestration          (Workflow only; Temporal only; no artifact FS)
  agent-workspace              (WorkspaceRef; WorkspaceRevisionMeasurement; SnapshotObject + ReviewSnapshotRef)
  agent-executor               (mutable worktree; no TreeRevision in result)
  agent-validation             (assemble → Completed*|Blocked* candidate envelopes)
  agent-report-validator       (expectedSource + exact snapshot identity; artifact RO)
  agent-reviewer               (authorized ReviewSnapshotRef / SnapshotObject RO)
Filesystem artifact store scoped by ExecutionScopeKey
+ global content-addressed SnapshotObject store
+ run-local ReviewSnapshotRef auth records
```

Authority for future committed Compose: official
[`temporalio/samples-server`](https://github.com/temporalio/samples-server) `compose/`.
Do **not** copy commands from the archived `temporalio/docker-compose` repository.

`temporal server start-dev` is an allowed individual convenience, not the production
topology template.

## Planned flow

### 1. Start Temporal — `planned`

```bash
# planned after TA003 — illustrative only
# Prefer samples-server compose with pinned TEMPORAL_VERSION
# docker compose -f <future-compose-file> up -d
```

or convenience:

```bash
# planned convenience — not production
# temporal server start-dev
```

Expected local endpoints (confirm at TA003): Frontend `localhost:7233`, UI
`localhost:8080`. Namespace design: `lewo-agent-dev`.

### 2. Start Workers — `planned`

```bash
# planned after TA004
# npm --prefix agent-orchestration run worker:orchestration
# npm --prefix agent-orchestration run worker:workspace
# npm --prefix agent-orchestration run worker:executor
# npm --prefix agent-orchestration run worker:validation
# npm --prefix agent-orchestration run worker:report-validator
# npm --prefix agent-orchestration run worker:reviewer
```

### 3. Start stub workflow — `planned`

```bash
# planned after TA004
# npm --prefix agent-orchestration run workflow:start -- \
#   --repository-key <canonical-key> --task-key <canonical-key> \
#   --base-revision <sha> \
#   --request-correlation-id <uuid-v4> \
#   --orchestration-policy-version 1.0.0 \
#   --policy-version 1.0.0
```

Trusted Client computes `workflowId = lewo:v1:<repositoryKey>:<taskKey>`.
Trusted start boundary / Workflow derives nominal `ExecutionScopeKey` from namespace +
workflowId + requestCorrelationId (not a caller-controlled input field).
Numeric budgets are **not** CLI flags; they come from `OrchestrationPolicyV1`.

Planned stage sequence:

```text
RunTaskWorkflow
→ ValidationStageResult.passed
  → CompletedImplementationReportCandidateEnvelope
  OR ValidationStageResult.blocked_external
  → BlockedImplementationReportCandidateEnvelope
  OR ExecutionStageResult.blocked (blockerEvidence binding + codes)
  → WorkspaceRevisionMeasurement (measurement binding + executionScopeKey)
  → BlockedImplementationReportCandidateEnvelope (executor_blocked)
→ validateImplementationReport(expectedSource; byte-verify; compose ReviewerEvidenceSet)
→ prepareReviewSnapshot → ReviewSnapshotRef { authorization payload, authorizationDigest }
→ runReviewer (scope/auth/evidence-set checks; atomic publish → review ArtifactBinding)
→ ReviewCandidateEnvelope (review + sourceImplementationReport + evidence/scope)
→ validateReviewResult(expected implementation/evidence/scope/snapshot/attempts)
→ ReadyForCommitResult | ExternalBlockedResult | …
```

Workflow obtains digests from Activity result `ArtifactBinding`s and never reads artifacts.
Workflow forwards validated `reviewerEvidenceSet` without recomputing its digest.
`getArtifactRefs` Query results are observational only and must not drive transitions.


### 4. Inspect UI — `planned`

Confirm `IMPLEMENTATION_REPORT_VALIDATING`, `REVIEW_SNAPSHOT_PREPARING`, and
`REVIEW_RESULT_VALIDATING`. Search Attributes use `RepositoryKey` / `TaskKey`.

### 5. Query result — `planned`

```bash
# planned after TA004
# npm --prefix agent-orchestration run workflow:query -- getRunStatus
# npm --prefix agent-orchestration run workflow:query -- getCurrentStage
# npm --prefix agent-orchestration run workflow:query -- getArtifactRefs
# npm --prefix agent-orchestration run workflow:query -- getAttemptSummary
```

Open-run Signal/Update: `requestCancellation` only.

### 6. Cancel execution — `planned`

```bash
# planned after TA004
# npm --prefix agent-orchestration run workflow:cancel -- <workflow-id>
```

### 7. Authorized rerun after terminal — `planned`

```bash
# planned after TA004 — Client start, not a Signal on closed Workflow
# npm --prefix agent-orchestration run workflow:authorize-rerun -- \
#   --repository-key <key> --task-key <key> \
#   --request-correlation-id <new-uuid-v4> \
#   --orchestration-policy-version 1.0.0 \
#   --authorize <operator>
```

New correlation ⇒ new ExecutionScopeKey ⇒ no reuse of prior run-local idempotency records.
Same local key with a different `canonicalInputDigest` fails closed.

### 8. Run tests — `planned`

```bash
# planned after TA005
# npm --prefix agent-orchestration test
# npm --prefix agent-orchestration run test:replay
```

Planned acceptance cases include:

```text
executor-blocked candidate does not require a validation-result binding
completed/blocked status incompatible with source branch rejected
workspace measurement wrong correlation/attempt rejected
Ready/ExternalBlocked stale attempt/evidence or wrong snapshot authorization rejected
authorized rerun isolates ExecutionScopeKey local records
SnapshotObject may reuse across scopes; ReviewSnapshotRef must not
authorization digest is payload-only (no self-reference)
cross-scope ReviewSnapshotRef rejected before model invocation
changed evidence set changes reviewer idempotency identity
same local idempotency key with different input digest fails closed
```

### 9. Reset local state — `planned`

```bash
# planned — wipe local Temporal volumes / artifact dir per TA003 docs
# docker compose -f <future-compose-file> down -v
# rm -rf .local/lewo-agent/runs   # illustrative local path only
```

Do not point reset procedures at product PostgreSQL volumes.

## Validation available today

From repository root:

```bash
# TA002 TypeScript bootstrap (no Temporal Server required)
npm ci --prefix agent-orchestration
npm --prefix agent-orchestration run check

# Existing .agent policy package gates
python3 scripts/verify-agent-policies.py
git status --short
git diff --check
```

These do **not** start Temporal and do **not** prove Worker behavior.

## Safety reminders

- Never expose Temporal UI/Frontend to the public Internet.
- Never invent a validation-result binding for executor-blocked paths.
- Never use bare Workflow ID as the local idempotency namespace.
- Never treat SnapshotObject reuse as ReviewSnapshotRef authorization reuse.
- Never accept TreeRevision from `agent-executor`.
- Never fully disable Worker network; Temporal endpoint must remain reachable.
- Never accept caller-supplied numeric correction/render budgets.
- Never treat agent-policy version mismatch as `ReviewVerdict.blocked`.
- Never claim single-VPS topology as HA.
