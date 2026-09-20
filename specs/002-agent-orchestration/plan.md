# Implementation Plan: Agent Orchestration Capability

> Historical design record (TA001 onward). The version and availability claims
> below are time-scoped; current operations are documented in
> [the orchestrator README](../../agent-orchestration/README.md).

**Branch**: `main` | **Date**: 2026-07-31 | **Spec**: [spec.md](spec.md)
**ADR**: [adrs/0001-temporal-agent-orchestration.md](adrs/0001-temporal-agent-orchestration.md)
**Research**: [research.md](research.md)

## Summary

Design (TA001) a Temporal TypeScript orchestration service that durably runs authorized
repository tasks through executor draft → deterministic validation **or** executor-blocked
measurement → discriminated implementation candidate envelope → trusted validate
implementation → logical `ReviewSnapshotRef` → reviewer envelope → trusted validate review →
bounded correction, stopping at `READY_FOR_COMMIT`. Provenance digests travel as
`ArtifactBinding` from producing Activities; Workflow never digests or reads artifacts.
Local idempotency is execution-scoped by `ExecutionScopeKey`. No runtime code ships in
TA001.

**Post-TA013 baseline:** TA001–TA013 are accepted as implementation. Primary operating
model is **local-first** (developer workstation). Optional VPS/Ansible is secondary.
TA014 (`authorizeRerun`) closes the execution plane. Campaign/plan orchestration is
capability `003-agent-development-control-plane`, not this package.

## System context

```mermaid
flowchart LR
  Op[Operator Client] --> TC[Temporal Client]
  TC --> TS[Temporal Service]
  TS --> OW[Orchestration Worker]
  TS --> WW[Workspace Worker]
  TS --> EW[Executor Worker]
  TS --> VW[Validation Worker]
  TS --> RV[Report Validator Worker]
  TS --> RW[Reviewer Worker]
  WW --> WS[Isolated Worktree]
  WW --> Meas[WorkspaceRevisionMeasurement]
  WW --> SnapObj[SnapshotObject store global]
  WW --> SnapAuth[ReviewSnapshotRef run-local]
  EW --> WS
  VW --> WS
  RW --> Snap[ReviewSnapshotRef RO]
  WW --> Art[(Artifact Store)]
  EW --> Art
  VW --> Art
  RW --> Art
  RV -->|read-only| Art
  Prod[(Product PostgreSQL)] -.->|no coupling| TS
  TDB[(Temporal Persistence)] --> TS
```

## State machine

```text
STARTED → CONTEXT_LOADED → WORKSPACE_READY → EXECUTOR_RUNNING
  → EXECUTION_DRAFTED → VALIDATION_RUNNING
    → VALIDATION_PASSED → assemble Completed* envelope → validate-impl
        → REVIEW_SNAPSHOT_PREPARING → REVIEW_RUNNING → REVIEW_RESULT_VALIDATING
          → ACCEPTED → READY_FOR_COMMIT
          → CHANGES_REQUIRED → CORRECTION_RUNNING
          → BLOCKED
    → VALIDATION blocked_external → assemble Blocked* (validation source)
    → VALIDATION_FAILED → CORRECTION_RUNNING  # no implementation report
  → EXECUTOR blocked → MEASURE_REVISION → assemble Blocked* (executor_blocked source)
Correction → new logical ReviewSnapshotRef within same ExecutionScopeKey
Authorized rerun → new requestCorrelationId → new ExecutionScopeKey
```

```mermaid
stateDiagram-v2
  [*] --> STARTED
  STARTED --> CONTEXT_LOADED
  CONTEXT_LOADED --> WORKSPACE_READY
  WORKSPACE_READY --> EXECUTOR_RUNNING
  EXECUTOR_RUNNING --> EXECUTION_DRAFTED
  EXECUTOR_RUNNING --> MEASURE_REVISION: executor blocked
  MEASURE_REVISION --> IMPLEMENTATION_ASSEMBLING
  EXECUTION_DRAFTED --> VALIDATION_RUNNING
  VALIDATION_RUNNING --> VALIDATION_PASSED
  VALIDATION_RUNNING --> VALIDATION_FAILED
  VALIDATION_RUNNING --> IMPLEMENTATION_ASSEMBLING: blocked_external
  VALIDATION_PASSED --> IMPLEMENTATION_ASSEMBLING
  IMPLEMENTATION_ASSEMBLING --> IMPLEMENTATION_REPORT_VALIDATING
  IMPLEMENTATION_REPORT_VALIDATING --> IMPLEMENTATION_REPORTED
  IMPLEMENTATION_REPORT_VALIDATING --> FAILED: implementation_report_invalid
  IMPLEMENTATION_REPORTED --> REVIEW_SNAPSHOT_PREPARING
  REVIEW_SNAPSHOT_PREPARING --> REVIEW_RUNNING
  REVIEW_RUNNING --> REVIEW_RESULT_VALIDATING
  REVIEW_RESULT_VALIDATING --> ACCEPTED
  REVIEW_RESULT_VALIDATING --> CHANGES_REQUIRED
  REVIEW_RESULT_VALIDATING --> BLOCKED: external blocked
  REVIEW_RESULT_VALIDATING --> REVIEW_RUNNING: render retry
  REVIEW_RESULT_VALIDATING --> FAILED: review_result_invalid
  VALIDATION_FAILED --> CORRECTION_RUNNING
  CHANGES_REQUIRED --> CORRECTION_RUNNING
  CORRECTION_RUNNING --> EXECUTION_DRAFTED
  VALIDATION_FAILED --> BLOCKED: correction_limit_exceeded
  CHANGES_REQUIRED --> BLOCKED: correction_limit_exceeded
  ACCEPTED --> READY_FOR_COMMIT
  READY_FOR_COMMIT --> [*]
  BLOCKED --> [*]
  CANCELLED --> [*]
  FAILED --> [*]
```

## Trusted validation and source sequence

```mermaid
sequenceDiagram
  participant W as RunTaskWorkflow
  participant M as measureWorkspaceRevision
  participant A as assembleImplementationReport
  participant VI as validateImplementationReport
  participant PS as prepareReviewSnapshot
  participant R as runReviewer
  participant VR as validateReviewResult
  alt executor blocked
    W->>M: WorkspaceRef + attempt/correlation
    M-->>W: WorkspaceRevisionMeasurement
    W->>A: ExecutorBlockedImplementationSource
    A-->>W: BlockedImplementationReportCandidateEnvelope
  else validation passed / blocked_external
    W->>A: Passed* or BlockedExternal* source
    A-->>W: Completed* or Blocked* envelope
  end
  W->>VI: ValidateImplementationReportInput expectedSource
  VI-->>W: ValidatedImplementationReport
  W->>PS: PrepareReviewSnapshotInput
  PS-->>W: ReviewSnapshotRef
  W->>R: RunReviewerInput
  R-->>W: ReviewCandidateEnvelope
  W->>VR: ValidateReviewResultInput
  VR-->>W: ValidatedReviewResult
```

Paths:

```text
# executor-blocked
ExecutionStageResult.blocked (blockerEvidence binding + externalBlockCodes)
→ measureWorkspaceRevision
→ WorkspaceRevisionMeasurement (measurement binding)
→ assemble BlockedImplementationReportCandidateEnvelope
→ validate exact executor-blocked source (ref+digest+codes)

# completed validation
ValidationStageResult.passed (validationResult binding)
→ PassedValidationImplementationSource
→ CompletedImplementationReportCandidateEnvelope

# validation blocker
ValidationStageResult.blocked_external (validationResult binding + codes)
→ BlockedExternalValidationImplementationSource
→ BlockedImplementationReportCandidateEnvelope
```

No optional trusted executor revision. No mandatory validation-result binding on
executor-blocked. Workflow obtains all needed digests from Activity result bindings.

## Execution-scoped idempotency

```text
ExecutionScopeKey = artifactDirectoryKey =
  base32(sha256(namespace + "\0" + workflowId + "\0" + requestCorrelationId))

Nominal; derived by trusted start boundary or Workflow from Temporal context.
NOT a caller-controlled RunTaskInput field.
```

| Stage | Key |
|-------|-----|
| workspace | `<scope>:workspace:0` |
| measure-revision | `<scope>:measure-revision:<logical-implementation-attempt>` |
| executor | `<scope>:executor:<logical-implementation-attempt>:render:<render-attempt>` |
| validation | `<scope>:validation:<logical-implementation-attempt>` |
| assemble | `<scope>:assemble:<logical-implementation-attempt>` |
| validate-impl | `<scope>:validate-impl:<report-digest>:<source-binding-digest>:<logical-implementation-attempt>` |
| prepare-snapshot | `<scope>:snapshot:<logical-review-attempt>:<implementation-report-digest>:<tree-revision>` |
| reviewer | `<scope>:review:<logical-review-attempt>:<implementation-report-digest>:<evidence-set-digest>:<tree-revision>:<authorization-digest>:render:<render-attempt>` |
| validate-review | `<scope>:validate-review:<candidate.review.digest>:<candidate.sourceImplementationReport.digest>:<candidate.reviewedEvidenceSetDigest>:<snapshot-id>:<authorization-digest>:<render-attempt>` |
| correction | `<scope>:correction:<logical-implementation-attempt>:render:<render-attempt>` |
| cleanup | `<scope>:cleanup` |

Rules:

```text
infra retry same ExecutionScopeKey + same canonicalInputDigest → reuse result
same key + different canonicalInputDigest → orchestration_invariant_failed
authorized rerun new requestCorrelationId → new ExecutionScopeKey
  → no run-local handles/results reused
SnapshotObjectRef MAY reuse globally by content address
ReviewSnapshotRef and other run-local results MUST NOT cross scopes

LocalIdempotencyRecord stores canonicalInputDigest: ActivityInputDigest for every
side-effect Activity cache hit.

sourceBindingDigest: SourceBindingDigest =
  sha256(versioned deterministic canonical serialization of
         ImplementationSourceProvenance)
  encoded as Sha256Digest<"implementation-source">

validate-review digests come from ReviewCandidateEnvelope bindings;
Workflow does not read review/implementation artifacts to build the key.

runReviewer infra retry of the same reviewer idempotency key
  → same ReviewCandidateEnvelope.review binding
new render attempt → new review artifact binding
```

## Snapshot object vs authorization

```text
SnapshotObjectRef → content-addressed; MAY reuse identical TreeRevision/contentDigest
ReviewSnapshotRef → per-logical-review authorization; new each logical attempt; scope-local
```

## Worker / task queue permission matrix

| Activity | Task Queue | filesystem | network egress | notes |
|----------|------------|------------|----------------|-------|
| `RunTaskWorkflow` | `agent-orchestration` | none | Temporal only | |
| workspace Activities | `agent-workspace` | worktree + measurement + snapshot stores | Temporal only | `WorkspaceRef`; ExecutionScopeKey paths |
| `measureWorkspaceRevision` | `agent-workspace` | worktree read | Temporal only | returns `WorkspaceRevisionMeasurement` |
| `prepareReviewSnapshot` | `agent-workspace` | SnapshotObject + ReviewSnapshotRef auth | Temporal only | per-attempt handle |
| `runExecutor` / `runCorrection` | `agent-executor` | mutable worktree + artifacts | Temporal + model allowlist | **no TreeRevision in result** |
| `runValidation` / `assembleImplementationReport` | `agent-validation` | worktree RO/exec + artifact RW | Temporal; external denied by default | discriminated envelopes |
| validate* | `agent-report-validator` | artifact RO | Temporal only | `expectedSource` / exact snapshot identity |
| `runReviewer` | `agent-reviewer` | ReviewSnapshotRef object RO + review artifacts | Temporal + reviewer model | evidence bindings verified before model; atomic review publish |
| `commitAcceptedRevision` | `agent-commit` | accepted scope + snapshot RO | Temporal; Git local only (no push) | exact acceptedRevision |

## Activity catalog

| Activity | Queue | Input | Output |
|----------|-------|-------|--------|
| measureWorkspaceRevision | workspace | WorkspaceRef + attempt/correlation | WorkspaceRevisionMeasurement |
| prepareReviewSnapshot | workspace | PrepareReviewSnapshotInput | ReviewSnapshotRef |
| runExecutor / runCorrection | executor | bindings/refs | ExecutionStageResult (bindings; no revision) |
| runValidation | validation | draft bindings | ValidationStageResult (bindings [+ codes]) |
| assembleImplementationReport | validation | ArtifactBindings + ImplementationSourceProvenance | ImplementationReportCandidateEnvelope |
| validateImplementationReport | report-validator | ValidateImplementationReportInput | ValidatedImplementationReport |
| runReviewer | reviewer | RunReviewerInput (evidence bindings) | ReviewCandidateEnvelope (review + sourceImplementationReport bindings) |
| validateReviewResult | report-validator | ValidateReviewResultInput (expectedImplementationReport binding) | ValidatedReviewResult |

### Source / status mappings

```text
PassedValidationImplementationSource → completed (no externalBlockCodes)
BlockedExternalValidationImplementationSource → blocked
ExecutorBlockedImplementationSource → blocked
failed_domain → no implementation report; correction evidence is ArtifactBinding
```

### Terminal invariants (summary)

**ReadyForCommitResult**: `executionScopeKey` equality across result/impl/review/
authorization/current Workflow; task/correlation equality; completed+accepted; current
attempts; validation/passed source equals current trusted validation source;
digest/revision/snapshot id+content+authorization equalities; policy versions equal;
schema compatible.
`reviewedImplementationReport == implementation.report` and
`reviewedEvidenceSetDigest == implementation.reviewerEvidenceSet.digest`.

**ExternalBlockedResult**: same scope/evidence/implementation-binding equalities;
task/correlation equality; blocked+blocked; current attempts; permitted blocked source;
digest + current ReviewSnapshotRef provenance; exact `externalBlockCodes` equality across
source/implementation/review/result.

**Exact terminal failure classifier**:

```text
artifact_digest_mismatch
  — digest-bound bytes mismatch
    (ArtifactBinding / SnapshotObjectRef.contentDigest /
     AuthorizationDigest of ReviewSnapshotAuthorizationPayloadV1 only /
     EvidenceSetDigest of ReviewerEvidenceSetPayloadV1 only)
  ActivityInputDigest is NOT digest-bound artifact/evidence bytes
review_revision_mismatch — TreeRevision predicates only
orchestration_invariant_failed — remaining cross-object mismatches
  including executionScopeKey mismatch (validate-impl / reviewer),
  input.evidenceSet ≠ implementation.reviewerEvidenceSet,
  evidence digest metadata mismatch (when payload rehash matches own digest),
  and same-key/different-input (ActivityInputDigest = semantic-input identity)
  (authorization/evidence payload rehash is always digest mismatch)

Precedence: digest > revision > invariant
```

## Orchestration policy budgets / exact policy mismatch

`OrchestrationPolicyV1`: correction 3 / executor render 2 / review render 2.

| Condition | Result |
|-----------|--------|
| Unknown AgentPolicyVersion before start | `unknown_agent_policy_version` |
| Unknown OrchestrationPolicyVersion before start | `unknown_orchestration_policy_version` |
| Agent policy became unavailable | `agent_policy_unavailable` |
| Assembled impl malformed/schema-invalid | `implementation_report_invalid` |
| Impl valid but policyVersion ≠ expected | `agent_policy_version_mismatch` |
| Review policyVersion ≠ expected | render retry → `review_result_invalid` |
| Real normative conflict | `normative_conflict` → `ExternalBlockedResult` |

## Security / threat model

| Asset | Threat | Preventive | Owner |
|-------|--------|------------|-------|
| Implementation source | Fake validation binding on executor block | Discriminated ImplementationSourceProvenance | TA004/TA006 |
| Candidate status | Blocked↔completed swap | Typed envelope branches | TA004 |
| Idempotency | Cross-rerun collision / same-key wrong input | ExecutionScopeKey + LocalIdempotencyRecord input digest | TA004/TA005/TA007 |
| Snapshot authorization | Reused handle across attempts/scopes | per-attempt ReviewSnapshotRef + scope | TA007/TA010 |
| Terminal evidence | Stale accept/block | Full Ready/ExternalBlocked invariants | TA004/TA005/TA010 |
| Executor revision | Forged TreeRevision | No field; WorkspaceRevisionMeasurement | TA004/TA007 |
| Policy codes | Ambiguous mismatch mapping | Exact single-outcome table | TA004 |
| Provenance digest | Assumed inside ArtifactRef | Canonical ArtifactBinding | TA004/TA006/TA007 |
| Failure codes | Ambiguous alternative-choice wording | Exact classifier + precedence | TA004/TA005 |
| Blocker codes | Dropped between stages | Source/impl/review/result equality | TA004/TA006/TA009/TA010 |
| Review evidence | Bare ArtifactRef drives verdict | evidence bindings + pre-model verify | TA004/TA010 |
| Review TOCTOU | Mutated after producer publish | producer binding + validateReviewResult | TA005/TA006/TA010 |
| Terminal failure evidence | Bare failureEvidenceRef | FailedResult.failureEvidence?: ArtifactBinding | TA004 |

## Observability

Search Attributes:

```text
RepositoryKey, TaskKey, AgentPolicyVersion, OrchestrationPolicyVersion,
RunOutcome, CurrentStage, CorrectionAttempt
```

Logs include ExecutionScopeKey, source kind/validationKind, logical attempts, render
attempts, measurement digests, snapshotId/objectId/authorizationDigest.

## Testing strategy

Acceptance scenarios (minimum additions):

1. Executor-blocked candidate does not require a validation-result binding.
2. Completed candidate with executor-blocked source rejected.
3. Blocked candidate with validation `passed` source rejected.
4. Validation blocked candidate with wrong validation kind rejected.
5. Workspace measurement from another correlation rejected.
6. Workspace measurement from another logical implementation attempt rejected.
7. Ready result with stale accepted review rejected.
8. Ready result with correct digest but wrong snapshot authorization rejected.
9. External blocked result with review from another logical attempt rejected.
10. Authorized rerun does not reuse run-local idempotency records from prior correlation.
11. Same logical attempt/tree/implementation digest in different scopes do not collide.
12. Infra retry within one scope returns the same handle.
13. SnapshotObject may reuse across scopes; authorization handle must not.
14. Stale local executor/validation/assemble result from past correlation is not reused.
15. Validation source digest available to Workflow without reading artifact.
16. Executor blocker evidence digest available to Workflow without reading artifact.
17. Validation result bytes ≠ binding → `artifact_digest_mismatch`.
18. Executor blocker evidence bytes ≠ binding → `artifact_digest_mismatch`.
19. Validation blocked source codes ≠ stage-result codes → candidate rejected.
20. Executor blocked source codes ≠ decoded executor-result codes → candidate rejected.
21. Blocked implementation codes ≠ source codes → implementation report invalid.
22. Reviewer codes ≠ implementation/source codes → terminal result not created.
23. Tree revision mismatch always → `review_revision_mismatch`.
24. Snapshot authorization-payload/hash mismatch against `AuthorizationDigest`
    (with matching revision) → `artifact_digest_mismatch` (FR-ORCH-095 / AC-ORCH-126 /
    FM-ORCH-030; not `orchestration_invariant_failed`).
25. Digest + revision both violated → `artifact_digest_mismatch` by precedence.
26. Completed validation source cannot contain externalBlockCodes.
27. `runReviewer` returns `review: ArtifactBinding`.
28. Review producer binding available to Workflow without reading artifact.
29. Review artifact changed after producer publish → `artifact_digest_mismatch`.
30. `ReviewCandidateEnvelope` with correct implementation ref but wrong digest rejected.
31. Correct implementation digest with wrong ref rejected.
32. Reviewer evidence actual bytes ≠ binding → model not invoked.
33. Bare evidence ref rejected by runtime decoder.
34. `ValidatedReviewProvenance.review` ≠ candidate binding → reject.
35. `validate-review` idempotency key built without Workflow-side artifact reads.
36. Failure evidence without digest binding fails decode.
37. Snapshot content digest uses canonical `SnapshotContentDigest` type.
38. Snapshot bytes mismatch classified exactly as `artifact_digest_mismatch`.
39–50. Prior snapshot/review/network/taxonomy scenarios remain.

## Delivery phases

### TA001 — Architecture package (this)

### TA002 — Bootstrap TS workspace

### TA003 — Local Temporal stack

### TA004 — Stub RunTaskWorkflow

Nominal digest / `ExecutionScopeKey` types; authorization payload/envelope contracts;
`executionScopeKey` terminal fields; `ValidateImplementationReportInput.expectedExecutionScopeKey`;
validated implementation scope invariant; `LocalIdempotencyRecord` input-digest guard;
runtime/type decoders; `ArtifactBinding` contracts; exact terminal failure-code
classifier and precedence; `ReviewCandidateEnvelope` binding contracts;
`FailedResult.failureEvidence` binding; stage-result decoders; discriminated
source/candidate contracts.

### TA005 — Integration + replay foundation (TA004 SUT)

Owns the Temporal integration/replay testing foundation and the replay deployment
gate (`Worker.runReplayHistory` in `check`) for the current TA004 stub SUT:
start/query/cancel; ordinary-start identity policies; ExecutionScopeKey observation;
exact queue isolation; input-digest guard / same-key different-input;
multi-failure precedence classification; supported policy-version `1.0.0` replay on
committed cancel histories; committed Event History safety validation.

Acceptance scenarios whose production SUT belongs to later phases remain normative
and MUST become executable gates when that owning production phase lands — TA005
does not fake them. Deferred examples: wrong-scope implementation validation
(TA006); authorization canonicalization (TA007); review artifact byte/TOCTOU
verification (TA006/later wiring); pre-model evidence equality (TA010); full
validate-review idempotency (TA006/TA010); authorized-rerun isolation (**TA014**
`authorizeRerun` + run-local store); changed-evidence idempotency (TA007/TA010).
See `agent-orchestration/test/TA005-coverage.md`.

### TA006 — Runtime report validation CLI

`validateImplementationReport` exact scope check; trusted `ReviewerEvidenceSet`
construction; evidence-set canonicalization; `ValidateReviewResult` evidence/scope
checks; `validateReviewResult` ArtifactBinding verification; exact candidate/expected
implementation binding equality; `validateImplementationReport` source/code equality;
ArtifactBinding byte verification. Executable wrong-scope implementation candidate
tests and review TOCTOU/byte verification gates land with this SUT (shared where
noted with TA010).

### TA007 — Workspace + ArtifactStore + snapshots

Authorization payload storage; canonical authorization serialization; `ExecutionScopeKey`
verification against Temporal context; authorization/evidence digest codecs;
`SnapshotContentDigest` / `AuthorizationDigest` encoding; digest-bound snapshot and
authorization verification; workspace measurement `ArtifactBinding`; canonical
`sourceBindingDigest` serialization; execution-scoped local store; global
`SnapshotObject` vs run-local authorization storage. Executable authorization
canonicalization replay and changed-evidence idempotency gates land with this SUT
(shared where noted with TA010).

### TA008 — Codex executor

### TA009 — Deterministic validation (`agent-validation`)

`ValidationStageResult` bindings and `blocked_external` codes.

### TA010 — Independent reviewer

`RunReviewerInput.evidenceSet == implementation.reviewerEvidenceSet` before model
invocation; pre-model evidence-set verification; reviewer key includes `EvidenceSetDigest`;
candidate/validated review evidence provenance; `runReviewer` atomic publish + review
`ArtifactBinding`; source/implementation/review code equality; current review
attempt/snapshot terminal checks; `ValidatedReviewResult` discriminated union.
Executable pre-model evidence-equality and full validate-review idempotency gates
land with this SUT (shared where noted with TA006).

### TA011 — Correction loop with policy budgets

New evidence set and review authorization per correction iteration; correction iteration
counters and source transitions; new logical `ReviewSnapshotRef` within scope.

### TA012 — CommitTaskWorkflow

Implemented: explicit `CommitTaskWorkflow` receives exact `acceptedRevision` from the
source `ReadyForCommitResult`. Orchestration Worker (Workflow-only) hosts the Workflow;
Git mutation runs Activity-only on `agent-commit` (`commitAcceptedRevision`).
`RunTaskWorkflow` still does **not** auto-commit. Local commit only — no `git push`,
PR creation, or next-task advancement (`authorizeRerun` is TA014, separate Client path).

CommitTaskWorkflow execution freezes semantic commit authority through
LocalIdempotencyStore canonical authority binding. Worker configuration drift during
the same commit execution cannot silently change target ref or commit identity.
The commit Activity uses `startToCloseTimeout: 10m` and no `heartbeatTimeout`
(synchronous Git transition without heartbeat progress).

### TA013.3 — Production lifecycle / recovery (final TA013 subphase)

**Status: accepted as implementation.** Live VPS apply remains a separate
explicit operator action and is **not** part of implementation acceptance.
**`RTO <= 4h` remains a target** until a Temporal+mTLS recovery drill PASSes
(distinct from PostgreSQL restore-drill evidence).

Ships backup/restore, retention, observability, upgrade/rollback, and
replay-gated deployment automation as Ansible/systemd-managed code for the
optional secondary VPS production profile. Primary product direction after
TA013 is **local-first** on a single developer workstation (see capability
`003`).

- Recovery model: single VPS NON-HA; Worker restart = Temporal normal path;
  host loss requires restore; RPO ≤ 24h; RTO ≤ 4h (target until Temporal+mTLS
  drill PASSes); twice-daily encrypted off-host restic backup (schedule bound
  ≤24h with margin); monthly restore drill. Backup is **not** HA/failover.
- Backup set: Temporal PostgreSQL databases via Model B `pg_dump`
  (`temporal` + `temporal_visibility` after Workers+Temporal quiesce;
  `--no-owner --no-acl`; role/password authority remains Ansible/Vault —
  not backup). Recovery reconstructs fresh databases (`DROP`+`CREATE`) then
  restores logical dumps with `ON_ERROR_STOP=1`. Plus all durable capability
  roots, local Git ODB/refs (no push), deployment metadata + canonical
  manifest.
- Restore / rollback / Temporal upgrade are **explicit playbooks**, never
  ordinary convergence.
- Temporal namespace retention baseline 30d; local closed-scope retention
  Temporal+7d = 37d; SnapshotObject mark-and-sweep (never age-only).
- Observability: Temporal Prometheus on `127.0.0.1:8000`; lifecycle textfile
  metrics; off-host dead-man heartbeat (host-loss requires external observer).
- Application release: stage under `releases/<sha>` → package checks →
  replay gate (candidate Workflow bundle) → attestation → atomic `current`
  switch. No `skip_replay` escape hatch.
- Controlled Temporal upgrade: schema before binary; sequential minors;
  fresh backup mandatory; no automatic schema downgrade; no implicit
  PostgreSQL major upgrade.

### TA013.2 — Production self-hosting (Ansible + systemd + Temporal)

**This pass ships deployment code only.** Live VPS apply requires a separate
explicit operator action after review.

- Ansible role `lewo_agent_orchestration` under `deploy/ansible/`
- Global capability-root map validation before directory create / service install
- Locked Unix identities per Worker + operator; no docker/sudo
- systemd hardened units with role BindPaths / ReadWritePaths / UnsetEnvironment(Git)
- Immutable release layout under `/opt/lewo-agent-orchestration/releases/<sha>`
- Pinned Node 26.5.0 (checksummed) and Temporal Server `v1.31.2` via custom
  `lewo-temporal-server` wrapper (ClaimMapper + Authorizer; noopAuthorizer forbidden)
- Dedicated Temporal PostgreSQL (`postgres:16.9-alpine` digest-pinned); UI disabled
- Frontend `127.0.0.1:7233` only; schema via matching admin-tools (no auto-setup)
- Provider child bubblewrap sandbox + env allowlist (executor/reviewer)
- nftables owned include for Worker egress (Temporal-only; model allowlist TBD by evidence)

Production topology (enforced by deployment code; single VPS explicitly non-HA):

- Temporal Service + dedicated Temporal PostgreSQL containerized
- application Workers as separate OS identities/services (not one privileged container)
- Temporal frontend and UI not public
- Worker → Temporal requires mTLS **and** server-side authorization
- capability roots are the filesystem contract for systemd bind/read-only mounts
- no generic Worker gets Docker socket access

### TA013.1 — containment substrate (prerequisite)

- Explicit `LEWO_RUNTIME_MODE=development|production`
- Capability-oriented filesystem roots (`LEWO_CAP_*`) replacing production
  `LEWO_STORAGE_ROOT` as filesystem authority
- Role-scoped ArtifactStore authority (producer write root + authorized read roots)
- Shared Temporal mTLS connection factory for all Workers + operator client
- Per-role capability config types; fail-closed startup before polling
- Development retains `LEWO_STORAGE_ROOT` as a derivation parent under `<root>/cap/…`

### TA014 — Auditable Authorized Rerun (accepted)

Final narrow closure of the Task Execution Plane (`002-agent-orchestration`).

- Separate trusted Client/CLI path `authorizeRerun` / `workflow:rerun` (not ordinary `workflow:start`)
- Allowed only when prior execution for `workflowId` is closed
- Fresh trusted UUIDv4 `requestCorrelationId` (caller cannot supply/reuse)
- New Temporal execution + new `ExecutionScopeKey`; no run-local reuse
- Base revision = current tip of configured trusted commit target ref (caller SHA /
  alternate ref forbidden); tip resolved via `readRefCommit` + configured
  `LEWO_COMMIT_TARGET_REF` / repository binding (no broad Client Git mutation)
- Auditable; no Signal-on-closed-Workflow; no auto-commit / push / next-task

See [spec.md](spec.md) TA014 section and `agent-orchestration/test/TA014-coverage.md`.
Plan/campaign orchestration remains owned by `003-agent-development-control-plane`.

## Open implementation details

TA014 `authorizeRerun` implementation is complete pending human acceptance.
No platform fork remains. Capability `003` is a separate design package
(architecture-only; no TA015 runtime started).
